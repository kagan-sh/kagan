#![expect(
    clippy::needless_pass_by_value,
    reason = "rquickjs callbacks receive their arguments by value"
)]

use std::fmt::Write as _;

use rquickjs::{
    Ctx, Exception, Object, Result as JsResult, TypedArray, Value as JsValue,
    function::{Func, Rest},
};
use sha2::{Digest, Sha256};

use super::encoding::{bytes_from_value, usv_string};

const MAX_RANDOM_BYTES: u32 = 16 * 1024 * 1024;

pub(super) fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set("__kg_random_bytes", Func::from(random_bytes))?;
    globals.set("__kg_sha256", Func::from(sha256))?;
    Ok(())
}

fn random_bytes(ctx: Ctx<'_>, size: u32) -> JsResult<TypedArray<'_, u8>> {
    if size > MAX_RANDOM_BYTES {
        return Err(Exception::throw_range(
            &ctx,
            &format!("randomBytes size {size} is larger than {MAX_RANDOM_BYTES} bytes"),
        ));
    }
    let len = usize::try_from(size)
        .map_err(|_| Exception::throw_range(&ctx, "randomBytes size does not fit memory"))?;
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).map_err(|error| {
        Exception::throw_internal(&ctx, &format!("random bytes failed: {error}"))
    })?;
    TypedArray::new(ctx, bytes)
}

fn sha256<'js>(
    ctx: Ctx<'js>,
    encoding: String,
    getters: Object<'js>,
    chunks: Rest<JsValue<'js>>,
) -> JsResult<String> {
    let mut hash = Sha256::new();
    for chunk in chunks.0 {
        if chunk.is_string() {
            hash.update(usv_string(&ctx, chunk)?.as_bytes());
        } else {
            hash.update(bytes_from_value(&ctx, chunk, &getters)?);
        }
    }
    let digest = hash.finalize();
    match encoding.to_ascii_lowercase().as_str() {
        "hex" => Ok(hex(&digest)),
        "base64" => Ok(base64(&digest)),
        other => Err(Exception::throw_type(
            &ctx,
            &format!("digest encoding `{other}` is not supported; use hex or base64"),
        )),
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map_or(0, |byte| u32::from(*byte));
        let b2 = chunk.get(2).map_or(0, |byte| u32::from(*byte));
        let packed = (b0 << 16) | (b1 << 8) | b2;
        let index = |shift: u32| usize::try_from((packed >> shift) & 0x3f).unwrap_or(0);
        let encoded = [
            TABLE[index(18)],
            TABLE[index(12)],
            if chunk.len() > 1 {
                TABLE[index(6)]
            } else {
                b'='
            },
            if chunk.len() > 2 {
                TABLE[index(0)]
            } else {
                b'='
            },
        ];
        for byte in encoded {
            out.push(char::from(byte));
        }
    }
    out
}
