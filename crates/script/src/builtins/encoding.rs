use rquickjs::{
    ArrayBuffer, Ctx, Exception, FromJs, Function, Object, Result as JsResult, TypedArray,
    Value as JsValue,
    convert::Coerced,
    function::{Func, Opt, This},
};

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

pub(super) fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set("__kg_utf8_encode", Func::from(utf8_encode))?;
    globals.set("__kg_encode_into", Func::from(utf8_encode_into))?;
    globals.set("__kg_utf8_decode", Func::from(utf8_decode))?;
    Ok(())
}

pub(super) fn utf8_encode<'js>(
    ctx: Ctx<'js>,
    input: Opt<JsValue<'js>>,
) -> JsResult<TypedArray<'js, u8>> {
    let text = match input.0 {
        Some(value) if !value.is_undefined() => usv_string(&ctx, value)?,
        _ => String::new(),
    };
    TypedArray::new(ctx, text.into_bytes())
}

pub(super) fn utf8_encode_into<'js>(
    ctx: Ctx<'js>,
    input: JsValue<'js>,
    destination: JsValue<'js>,
) -> JsResult<Object<'js>> {
    let text = usv_string(&ctx, input)?;
    let destination = TypedArray::<u8>::from_value(destination).map_err(|_| {
        Exception::throw_type(
            &ctx,
            "TextEncoder.encodeInto(source, destination) expects a Uint8Array destination",
        )
    })?;
    let capacity = destination.len();
    let mut written = 0;
    let mut read = 0;
    for character in text.chars() {
        if written + character.len_utf8() > capacity {
            break;
        }
        written += character.len_utf8();
        read += character.len_utf16();
    }
    if written > 0 {
        let chunk = TypedArray::<u8>::new(ctx.clone(), &text.as_bytes()[..written])?;
        let set: Function = destination.get("set")?;
        set.call::<_, ()>((This(destination.clone()), chunk))?;
    }
    let result = Object::new(ctx)?;
    result.set("read", read)?;
    result.set("written", written)?;
    Ok(result)
}

pub(super) fn utf8_decode<'js>(
    ctx: Ctx<'js>,
    fatal: bool,
    ignore_bom: bool,
    pending_value: JsValue<'js>,
    started: bool,
    input: Opt<JsValue<'js>>,
    stream: bool,
) -> JsResult<Object<'js>> {
    let mut bytes = bytes_from_value(&ctx, pending_value)?;
    let input = match input.0 {
        Some(value) if !value.is_undefined() && !value.is_null() => bytes_from_value(&ctx, value)?,
        _ => Vec::new(),
    };
    bytes.extend_from_slice(&input);

    let mut start = 0;
    let mut next_started = started;
    if !started {
        if !ignore_bom && stream && bytes.len() < BOM.len() && BOM.starts_with(&bytes) {
            let result = Object::new(ctx.clone())?;
            result.set("text", String::new())?;
            result.set("pending", TypedArray::new(ctx, bytes)?)?;
            result.set("started", false)?;
            return Ok(result);
        }
        if !ignore_bom && bytes.starts_with(&BOM) {
            start = BOM.len();
        }
        next_started = !bytes.is_empty();
    }

    let mut end = bytes.len();
    if stream {
        end -= incomplete_tail(&bytes[start..]);
    } else {
        next_started = false;
    }

    let slice = &bytes[start..end];
    let text = if fatal {
        match std::str::from_utf8(slice) {
            Ok(text) => text.to_owned(),
            Err(_) => {
                return Err(Exception::throw_type(
                    &ctx,
                    "TextDecoder.decode received invalid UTF-8 data",
                ));
            }
        }
    } else {
        String::from_utf8_lossy(slice).into_owned()
    };
    let rest = if stream {
        bytes[end..].to_vec()
    } else {
        Vec::new()
    };
    let result = Object::new(ctx.clone())?;
    result.set("text", text)?;
    result.set("pending", TypedArray::new(ctx, rest)?)?;
    result.set("started", next_started)?;
    Ok(result)
}

fn incomplete_tail(bytes: &[u8]) -> usize {
    let len = bytes.len();
    for back in 1..=len.min(3) {
        let byte = bytes[len - back];
        if byte & 0xC0 == 0x80 {
            continue;
        }
        let expected = match byte {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return 0,
        };
        if back >= expected {
            return 0;
        }
        let valid = bytes.get(len - back + 1).is_none_or(|&next| match byte {
            0xE0 => (0xA0..=0xBF).contains(&next),
            0xED => (0x80..=0x9F).contains(&next),
            0xF0 => (0x90..=0xBF).contains(&next),
            0xF4 => (0x80..=0x8F).contains(&next),
            _ => true,
        });
        return if valid { back } else { 0 };
    }
    0
}

// The bytes of an ArrayBuffer or any view onto one, copied out.
pub(super) fn bytes_from_value<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<Vec<u8>> {
    let not_buffer =
        || Exception::throw_type(ctx, "expected an ArrayBuffer, a typed array or a DataView");
    if let Some(buffer) = ArrayBuffer::from_value(value.clone()) {
        // SAFETY: no JavaScript runs between borrowing and copying the bytes.
        return Ok(unsafe { buffer.as_bytes() }.unwrap_or_default().to_vec());
    }
    let array_buffer: Object = ctx.globals().get("ArrayBuffer")?;
    let is_view: Function = array_buffer.get("isView")?;
    if !is_view.call::<_, bool>((value.clone(),))? {
        return Err(not_buffer());
    }
    let view = value.into_object().ok_or_else(not_buffer)?;
    let buffer = ArrayBuffer::from_value(view.get("buffer")?).ok_or_else(not_buffer)?;
    let offset: usize = view.get("byteOffset")?;
    let length: usize = view.get("byteLength")?;
    // SAFETY: all JavaScript property reads finished above; only slice and copy the bytes.
    Ok(unsafe { buffer.as_bytes() }
        .and_then(|bytes| bytes.get(offset..offset + length))
        .unwrap_or_default()
        .to_vec())
}

pub(super) fn usv_string<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<String> {
    let string = Coerced::<rquickjs::String>::from_js(ctx, value)?.0;
    match string.to_string() {
        Ok(text) => Ok(text),
        Err(rquickjs::Error::Utf8(_)) => {
            let prototype: Object = ctx.globals().get::<_, Object>("String")?.get("prototype")?;
            let well_formed: Function = prototype.get("toWellFormed")?;
            well_formed.call::<_, String>((This(string),))
        }
        Err(error) => Err(error),
    }
}
