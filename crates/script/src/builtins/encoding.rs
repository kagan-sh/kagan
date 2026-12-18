#![expect(
    clippy::needless_pass_by_value,
    reason = "rquickjs callbacks receive their arguments by value"
)]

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
    getters: Object<'js>,
) -> JsResult<Object<'js>> {
    let text = usv_string(&ctx, input)?;
    let destination = TypedArray::<u8>::from_value(destination).map_err(|_| {
        Exception::throw_type(
            &ctx,
            "TextEncoder.encodeInto(source, destination) expects a Uint8Array destination",
        )
    })?;
    let get_length: Function = getters.get("typedArrayByteLength")?;
    let length: f64 = get_length.call::<_, f64>((This(destination.clone()),))?;
    let capacity = view_index(length, usize::MAX).ok_or_else(|| {
        Exception::throw_type(
            &ctx,
            "TextEncoder.encodeInto(source, destination) expects a Uint8Array destination",
        )
    })?;
    let mut written = 0;
    let mut read = 0;
    for character in text.chars() {
        let width = character.len_utf8();
        if written + width > capacity {
            break;
        }
        written += width;
        read += character.len_utf16();
    }
    if written > 0 {
        let chunk = TypedArray::<u8>::new(ctx.clone(), &text.as_bytes()[..written])?;
        let set: Function = getters.get("typedArraySet")?;
        set.call::<_, ()>((This(destination.clone()), chunk))?;
    }
    let result = Object::new(ctx)?;
    result.set("read", read)?;
    result.set("written", written)?;
    Ok(result)
}

pub(super) fn utf8_decode<'js>(
    ctx: Ctx<'js>,
    flags: u8,
    pending_value: JsValue<'js>,
    input: Opt<JsValue<'js>>,
    getters: Object<'js>,
) -> JsResult<Object<'js>> {
    let fatal = flags & 1 != 0;
    let ignore_bom = flags & 2 != 0;
    let started = flags & 4 != 0;
    let stream = flags & 8 != 0;
    let mut bytes = bytes_from_value(&ctx, pending_value, &getters)?;
    let input = match input.0 {
        Some(value) if !value.is_undefined() && !value.is_null() => {
            bytes_from_value(&ctx, value, &getters)?
        }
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
pub(super) fn bytes_from_value<'js>(
    ctx: &Ctx<'js>,
    value: JsValue<'js>,
    getters: &Object<'js>,
) -> JsResult<Vec<u8>> {
    let not_buffer =
        || Exception::throw_type(ctx, "expected an ArrayBuffer, a typed array or a DataView");
    if let Some(buffer) = ArrayBuffer::from_value(value.clone()) {
        // SAFETY: no JavaScript runs between borrowing and copying the bytes.
        return Ok(unsafe { buffer.as_bytes() }.unwrap_or_default().to_vec());
    }
    let raw = value.as_raw();
    // SAFETY: the query only reads the value's class and runs no script.
    let is_data_view = unsafe { rquickjs::qjs::JS_IsDataView(raw) };
    // SAFETY: the query only reads the value's class and runs no script.
    let is_typed_array = unsafe { rquickjs::qjs::JS_GetTypedArrayType(raw) } >= 0;
    if !is_data_view && !is_typed_array {
        return Err(not_buffer());
    }
    let (buffer_key, offset_key, length_key) = if is_data_view {
        ("dataViewBuffer", "dataViewByteOffset", "dataViewByteLength")
    } else {
        (
            "typedArrayBuffer",
            "typedArrayByteOffset",
            "typedArrayByteLength",
        )
    };
    let get_buffer: Function = getters.get(buffer_key)?;
    let buffer_value: JsValue = get_buffer.call::<_, JsValue>((This(value.clone()),))?;
    let buffer = ArrayBuffer::from_value(buffer_value).ok_or_else(not_buffer)?;
    let get_offset: Function = getters.get(offset_key)?;
    let offset: f64 = get_offset.call::<_, f64>((This(value.clone()),))?;
    let get_length: Function = getters.get(length_key)?;
    let length: f64 = get_length.call::<_, f64>((This(value.clone()),))?;
    let buffer_len = buffer.len();
    let offset = view_index(offset, buffer_len).ok_or_else(not_buffer)?;
    let length = view_index(length, buffer_len).ok_or_else(not_buffer)?;
    // SAFETY: all getters finished above; only slice and copy the bytes.
    let bytes = unsafe { buffer.as_bytes() }.ok_or_else(not_buffer)?;
    let end = offset
        .checked_add(length)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(not_buffer)?;
    Ok(bytes[offset..end].to_vec())
}

fn view_index(value: f64, len: usize) -> Option<usize> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 {
        return None;
    }
    let index = format!("{value:.0}").parse::<usize>().ok()?;
    (index <= len).then_some(index)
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
