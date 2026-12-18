#![expect(
    clippy::needless_pass_by_value,
    reason = "rquickjs callbacks receive their arguments by value"
)]

use rquickjs::{
    Ctx, Object, Result as JsResult, Value as JsValue,
    function::{Func, Opt, Rest},
    module::{Declarations, Exports, ModuleDef},
};

const WINDOWS: bool = cfg!(windows);
const EXPORTS: &[&str] = &[
    "join",
    "resolve",
    "normalize",
    "isAbsolute",
    "dirname",
    "basename",
    "extname",
    "relative",
    "parse",
    "format",
    "sep",
    "delimiter",
];

pub(crate) struct PathModule;

impl ModuleDef for PathModule {
    fn declare(declarations: &Declarations<'_>) -> JsResult<()> {
        for name in EXPORTS {
            declarations.declare(*name)?;
        }
        declarations.declare("default")?;
        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> JsResult<()> {
        let path = object(ctx)?;
        for name in EXPORTS {
            exports.export(*name, path.get::<_, JsValue<'js>>(*name)?)?;
        }
        exports.export("default", path)?;
        Ok(())
    }
}

pub(super) fn object<'js>(ctx: &Ctx<'js>) -> JsResult<Object<'js>> {
    let path = Object::new(ctx.clone())?;
    path.set("join", Func::from(join))?;
    path.set("resolve", Func::from(resolve))?;
    path.set("normalize", Func::from(normalize))?;
    path.set("isAbsolute", Func::from(is_absolute))?;
    path.set("dirname", Func::from(dirname))?;
    path.set("basename", Func::from(basename))?;
    path.set("extname", Func::from(extname))?;
    path.set("relative", Func::from(relative))?;
    path.set("parse", Func::from(parse))?;
    path.set("format", Func::from(format_path))?;
    path.set("sep", sep_str())?;
    path.set("delimiter", if WINDOWS { ";" } else { ":" })?;
    Ok(path)
}

fn sep_str() -> &'static str {
    if WINDOWS { "\\" } else { "/" }
}

fn join(args: Rest<String>) -> String {
    let joined = args
        .0
        .iter()
        .map(String::as_str)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(sep_str());
    normalize_path(&joined)
}

fn resolve(args: Rest<String>) -> String {
    let parts: Vec<String> = args.0;
    let absolute_index = parts.iter().rposition(|part| is_absolute(part.clone()));
    let Some(index) = absolute_index else {
        let cwd = std::env::current_dir().map_or_else(
            |_| sep_str().to_owned(),
            |path| path.to_string_lossy().into_owned(),
        );
        let mut base = cwd;
        for part in &parts {
            base.push_str(sep_str());
            base.push_str(part);
        }
        return normalize_path(&base);
    };
    let mut combined = parts[index].clone();
    for part in parts
        .iter()
        .skip(absolute_index.map_or(0, |index| index + 1))
    {
        combined.push_str(sep_str());
        combined.push_str(part);
    }
    normalize_path(&combined)
}

fn normalize(parts: Rest<String>) -> String {
    normalize_path(&parts.0.join(sep_str()))
}

fn is_absolute(path: String) -> bool {
    if WINDOWS {
        let bytes = path.as_bytes();
        path.starts_with('/')
            || path.starts_with('\\')
            || (bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && (bytes[2] == b'/' || bytes[2] == b'\\'))
    } else {
        path.starts_with('/')
    }
}

fn normalize_path(input: &str) -> String {
    let (root, rest) = split_root(input);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(|c| c == '/' || (WINDOWS && c == '\\')) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if root.is_empty() {
                    parts.push("..");
                }
            }
            part => parts.push(part),
        }
    }
    let body = parts.join(sep_str());
    if root.is_empty() {
        if body.is_empty() { ".".into() } else { body }
    } else if body.is_empty() {
        root.to_owned()
    } else if root.ends_with('/') || root.ends_with('\\') {
        format!("{root}{body}")
    } else {
        format!("{root}{}{body}", sep_str())
    }
}

fn split_root(input: &str) -> (&str, &str) {
    if WINDOWS {
        let bytes = input.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\')
        {
            return (&input[..3], &input[3..]);
        }
        if let Some(rest) = input
            .strip_prefix('\\')
            .and_then(|rest| rest.strip_prefix('\\'))
        {
            let _ = rest;
            return ("\\\\", input.trim_start_matches(['\\', '/']));
        }
    }
    if input.starts_with('/') {
        ("/", input.trim_start_matches('/'))
    } else {
        ("", input)
    }
}

fn dirname(path: String) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return if is_absolute(path) {
            sep_str().into()
        } else {
            ".".into()
        };
    }
    match trimmed.rfind(['/', '\\']) {
        Some(0) if trimmed.starts_with('/') => "/".into(),
        Some(index) if WINDOWS && index == 2 && trimmed.as_bytes()[1] == b':' => {
            trimmed[..=index].into()
        }
        Some(index) => trimmed[..index].trim_end_matches(['/', '\\']).to_owned(),
        None => ".".into(),
    }
}

fn basename(path: String, suffix: Opt<String>) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_owned();
    match suffix.0 {
        Some(suffix) if !suffix.is_empty() && base.ends_with(&suffix) && base != suffix => {
            base[..base.len() - suffix.len()].to_owned()
        }
        _ => base,
    }
}

fn extname(path: String) -> String {
    let base = basename(path, Opt(None));
    match base.rfind('.') {
        Some(index) if index > 0 => base[index..].to_owned(),
        _ => String::new(),
    }
}

fn parse(ctx: Ctx<'_>, path: String) -> JsResult<Object<'_>> {
    let root = split_root(&path).0.to_owned();
    let base = basename(path.clone(), Opt(None));
    let ext = extname(path.clone());
    let name = base.strip_suffix(&ext).unwrap_or(&base).to_owned();
    let dir = dirname(path.clone());
    let out = Object::new(ctx)?;
    out.set("root", root)?;
    out.set(
        "dir",
        if dir == "." && !path_has_sep(&path) {
            String::new()
        } else {
            dir
        },
    )?;
    out.set("base", base)?;
    out.set("ext", ext)?;
    out.set("name", name)?;
    Ok(out)
}

fn path_has_sep(path: &str) -> bool {
    path.contains('/') || (WINDOWS && path.contains('\\'))
}

fn format_path(ctx: Ctx<'_>, value: JsValue<'_>) -> JsResult<String> {
    let object = value
        .into_object()
        .ok_or_else(|| rquickjs::Exception::throw_type(&ctx, "path.format expects an object"))?;
    let dir: Option<String> = object.get("dir")?;
    let root: Option<String> = object.get("root")?;
    let base: Option<String> = object.get("base")?;
    let name: Option<String> = object.get("name")?;
    let ext: Option<String> = object.get("ext")?;
    if let Some(base) = base.filter(|base| !base.is_empty()) {
        return Ok(match dir.filter(|dir| !dir.is_empty()) {
            Some(dir) => format!("{dir}{}{base}", sep_str()),
            None => base,
        });
    }
    let base = format!("{}{}", name.unwrap_or_default(), ext.unwrap_or_default());
    match dir.filter(|dir| !dir.is_empty()) {
        Some(dir) => Ok(format!("{dir}{}{base}", sep_str())),
        None => Ok(format!("{}{base}", root.unwrap_or_default())),
    }
}

fn relative(from: String, to: String) -> String {
    let from = resolve(Rest(vec![from]));
    let to = resolve(Rest(vec![to]));
    let from_parts: Vec<&str> = from
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let to_parts: Vec<&str> = to
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let common = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts = Vec::new();
    for _ in common..from_parts.len() {
        parts.push("..".to_owned());
    }
    for part in &to_parts[common..] {
        parts.push((*part).to_owned());
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join(sep_str())
    }
}
