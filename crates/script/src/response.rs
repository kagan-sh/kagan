use std::rc::Rc;

use rquickjs::{
    ArrayBuffer, Ctx, IntoJs, Object, Promise, Result as JsResult, TypedArray, Value as JsValue,
    function::Func,
};

/// A fetch-style response object the script receives from an embedder host call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    status: u16,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    #[must_use]
    pub fn new(status: u16, url: impl Into<String>, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            url: url.into(),
            headers: Vec::new(),
            body: body.into(),
        }
    }

    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub(crate) fn into_js<'js>(self, ctx: &Ctx<'js>) -> JsResult<JsValue<'js>> {
        let response = Object::new(ctx.clone())?;
        response.set("status", self.status)?;
        response.set("ok", (200..300).contains(&self.status))?;
        response.set("url", self.url)?;
        response.set("headers", headers_object(ctx, self.headers)?)?;
        let body = Rc::new(self.body);
        let text = Rc::new(String::from_utf8_lossy(&body).into_owned());
        let text_body = Rc::clone(&text);
        response.set(
            "text",
            Func::from(move |ctx: Ctx<'js>| -> JsResult<Promise<'js>> {
                resolved(&ctx, text_body.as_str())
            }),
        )?;
        let json_text = text;
        response.set(
            "json",
            Func::from(move |ctx: Ctx<'js>| -> JsResult<Promise<'js>> {
                let (promise, resolve, reject) = Promise::new(&ctx)?;
                match ctx.json_parse(json_text.as_str()) {
                    Ok(value) => resolve.call::<_, ()>((value,))?,
                    Err(rquickjs::Error::Exception) => {
                        reject.call::<_, ()>((ctx.catch(),))?;
                    }
                    Err(error) => return Err(error),
                }
                Ok(promise)
            }),
        )?;
        let buffer_body = body.clone();
        response.set(
            "arrayBuffer",
            Func::from(move |ctx: Ctx<'js>| -> JsResult<Promise<'js>> {
                let buffer = ArrayBuffer::new_copy(ctx.clone(), buffer_body.as_slice())?;
                resolved(&ctx, buffer)
            }),
        )?;
        let byte_body = body;
        response.set(
            "bytes",
            Func::from(move |ctx: Ctx<'js>| -> JsResult<Promise<'js>> {
                let bytes = TypedArray::<u8>::new_copy(ctx.clone(), byte_body.as_slice())?;
                resolved(&ctx, bytes)
            }),
        )?;
        Ok(response.into_value())
    }
}

fn resolved<'js>(ctx: &Ctx<'js>, value: impl IntoJs<'js>) -> JsResult<Promise<'js>> {
    let (promise, resolve, _) = Promise::new(ctx)?;
    resolve.call::<_, ()>((value,))?;
    Ok(promise)
}

fn headers_object<'js>(ctx: &Ctx<'js>, headers: Vec<(String, String)>) -> JsResult<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    let headers = Rc::new(headers);
    let get_headers = headers.clone();
    object.set(
        "get",
        Func::from(move |name: String| -> Option<String> {
            get_headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(&name))
                .map(|(_, value)| value.clone())
        }),
    )?;
    object.set(
        "has",
        Func::from(move |name: String| -> bool {
            headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(&name))
        }),
    )?;
    Ok(object)
}

pub(crate) enum Reply {
    Value(crate::Value),
    Response(Response),
}

impl Reply {
    pub(crate) fn into_js<'js>(self, ctx: &Ctx<'js>) -> JsResult<JsValue<'js>> {
        match self {
            Reply::Value(value) => crate::value::into_js(ctx, value),
            Reply::Response(response) => response.into_js(ctx),
        }
    }
}
