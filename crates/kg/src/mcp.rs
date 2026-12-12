use std::io::{self, BufRead, Read as _, Write};

use kg_domain::{AgentTool, InteractionOption, Op, OpError, OpResult, ThreadId, ThreadOp};
use serde::Deserialize;
use serde_json::{Value, json};

const MODERN: &[&str] = &["2026-07-28"];
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const THREAD_ASK: &str = "thread_ask";
// One request is one JSON line. A tool's arguments are capped at 8 KiB, so a megabyte is already
// generous; a longer line is answered and its rest discarded, so a client cannot grow the app.
pub(crate) const LINE_MAX: u64 = 1 << 20;

#[derive(Deserialize)]
struct Request {
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

struct Error {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Error {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

// Speaks both MCP eras: the `initialize` handshake and per-request `_meta` (2026-07-28).
pub(crate) fn run(
    thread: &ThreadId,
    mut input: impl BufRead,
    mut output: impl Write,
    mut call: impl FnMut(Op) -> Result<OpResult, OpError>,
) -> io::Result<()> {
    while let Some(line) = read_capped_line(&mut input, LINE_MAX, true)? {
        let (id, reply) = match line {
            CappedLine::TooLong => (
                Value::Null,
                Err(Error::new(
                    -32600,
                    format!("a request line may be at most {} MiB", LINE_MAX >> 20),
                )),
            ),
            CappedLine::Text(line) => {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Request>(&line) {
                    Ok(request) => {
                        let Some(id) = request.id else { continue };
                        (
                            id,
                            handle(thread, &request.method, &request.params, &mut call),
                        )
                    }
                    Err(error) => (Value::Null, Err(Error::new(-32700, error.to_string()))),
                }
            }
        };
        let message = match reply {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => {
                let mut body = json!({ "code": error.code, "message": error.message });
                if let Some(data) = error.data {
                    body["data"] = data;
                }
                json!({ "jsonrpc": "2.0", "id": id, "error": body })
            }
        };
        serde_json::to_writer(&mut output, &message)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

pub(crate) enum CappedLine {
    Text(String),
    TooLong,
}

pub(crate) fn read_capped_line(
    reader: &mut impl BufRead,
    max: u64,
    discard_overflow: bool,
) -> io::Result<Option<CappedLine>> {
    let mut line = Vec::new();
    if reader.by_ref().take(max + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > max && !line.ends_with(b"\n") {
        if discard_overflow {
            let mut chunk = Vec::new();
            while reader.by_ref().take(8192).read_until(b'\n', &mut chunk)? > 0
                && !chunk.ends_with(b"\n")
            {
                chunk.clear();
            }
        }
        return Ok(Some(CappedLine::TooLong));
    }
    if line.ends_with(b"\n") {
        line.pop();
        if line.ends_with(b"\r") {
            line.pop();
        }
    }
    String::from_utf8(line)
        .map(|line| Some(CappedLine::Text(line)))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn handle(
    thread: &ThreadId,
    method: &str,
    params: &Value,
    call: &mut impl FnMut(Op) -> Result<OpResult, OpError>,
) -> Result<Value, Error> {
    if let Some(requested) = params["_meta"][VERSION_KEY].as_str()
        && !MODERN.contains(&requested)
    {
        return Err(Error {
            code: -32022,
            message: "Unsupported protocol version".into(),
            data: Some(json!({ "supported": MODERN, "requested": requested })),
        });
    }
    let server = json!({ "name": "kagan", "version": env!("CARGO_PKG_VERSION") });
    match method {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = LEGACY
                .iter()
                .find(|&&known| known == requested)
                .unwrap_or(&LEGACY[0]);
            let (instructions, _) = tools(thread, call)?;
            Ok(with_instructions(
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": server,
                }),
                instructions,
            ))
        }
        "server/discover" => {
            let (instructions, _) = tools(thread, call)?;
            Ok(with_instructions(
                json!({
                    "resultType": "complete",
                    "supportedVersions": MODERN.iter().chain(LEGACY).collect::<Vec<_>>(),
                    "capabilities": { "tools": {} },
                    "_meta": { "io.modelcontextprotocol/serverInfo": server },
                    "ttlMs": 0,
                    "cacheScope": "private",
                }),
                instructions,
            ))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            let (_, tools) = tools(thread, call)?;
            Ok(json!({
                "resultType": "complete",
                "tools": tools,
                "ttlMs": 0,
                "cacheScope": "private",
            }))
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Err(Error::new(-32602, "tools/call needs a name"));
            };
            let (text, is_error) = if name == THREAD_ASK {
                call_thread_ask(thread, &params["arguments"], call)?
            } else {
                let op = Op::Thread(ThreadOp::CallTool {
                    id: thread.clone(),
                    name: name.to_owned(),
                    input: match &params["arguments"] {
                        Value::Null => json!({}),
                        arguments => arguments.clone(),
                    },
                });
                match call(op) {
                    Ok(OpResult::ToolReply { text, is_error }) => (text, is_error),
                    Ok(other) => return Err(unexpected(&other)),
                    Err(error) => (error.to_string(), true),
                }
            };
            Ok(json!({
                "resultType": "complete",
                "content": [{ "type": "text", "text": text }],
                "isError": is_error,
            }))
        }
        _ => Err(Error::new(-32601, format!("unknown method {method}"))),
    }
}

#[derive(Deserialize)]
struct ThreadAskInput {
    title: String,
    options: Vec<ThreadAskOption>,
    #[serde(default)]
    other: bool,
    thread_id: Option<String>,
}

#[derive(Deserialize)]
struct ThreadAskOption {
    id: String,
    label: String,
    #[serde(default)]
    description: Option<String>,
}

fn thread_ask_tool() -> AgentTool {
    AgentTool {
        name: THREAD_ASK.into(),
        description: "Ask the person a multiple-choice question in the kagan UI instead of plain text. Waits for their answer and returns the chosen option.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "title": {
                    "type": "string",
                    "description": "Short question shown on the card"
                },
                "options": {
                    "type": "array",
                    "minItems": 1,
                    "description": "Choices to present",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "label": { "type": "string" },
                            "description": { "type": "string" }
                        },
                        "required": ["id", "label"],
                        "additionalProperties": false
                    }
                },
                "other": {
                    "type": "boolean",
                    "default": false,
                    "description": "Allow a free-text \"Other\" answer"
                },
                "thread_id": {
                    "type": "string",
                    "description": "Defaults to the MCP server's --thread ID"
                }
            },
            "required": ["title", "options"],
            "additionalProperties": false
        }),
    }
}

fn call_thread_ask(
    thread: &ThreadId,
    arguments: &Value,
    call: &mut impl FnMut(Op) -> Result<OpResult, OpError>,
) -> Result<(String, bool), Error> {
    let raw = match arguments {
        Value::Null => json!({}),
        value => value.clone(),
    };
    let input: ThreadAskInput = match serde_json::from_value(raw) {
        Ok(input) => input,
        Err(error) => return Ok((format!("invalid thread_ask arguments: {error}"), true)),
    };
    if input.options.is_empty() {
        return Ok(("thread_ask requires at least one option".into(), true));
    }
    let target = input
        .thread_id
        .filter(|id| !id.trim().is_empty())
        .map_or_else(|| thread.clone(), ThreadId);
    let options = input
        .options
        .into_iter()
        .map(|option| InteractionOption {
            id: option.id,
            label: option.label,
            description: option.description,
            role: None,
        })
        .collect();
    let op = Op::Thread(ThreadOp::Ask {
        id: target,
        title: input.title,
        options,
        describe: Vec::new(),
        other: input.other,
        fields: None,
    });
    match call(op) {
        Ok(OpResult::Answered { option, text }) => {
            let reply = if option == InteractionOption::CANCEL {
                "cancelled".to_owned()
            } else {
                text
            };
            Ok((reply, false))
        }
        Ok(OpResult::Text(text)) => Ok((text, false)),
        Ok(other) => Err(unexpected(&other)),
        Err(error) => Ok((error.to_string(), true)),
    }
}

fn tools(
    thread: &ThreadId,
    call: &mut impl FnMut(Op) -> Result<OpResult, OpError>,
) -> Result<(Option<String>, Value), Error> {
    match call(Op::Thread(ThreadOp::Tools { id: thread.clone() })) {
        Ok(OpResult::Tools {
            instructions,
            mut tools,
        }) => {
            if !tools.iter().any(|tool| tool.name == THREAD_ASK) {
                tools.push(thread_ask_tool());
            }
            Ok((instructions, json!(tools)))
        }
        Ok(other) => Err(unexpected(&other)),
        Err(error) => Err(Error::new(-32603, error.to_string())),
    }
}

fn with_instructions(mut result: Value, instructions: Option<String>) -> Value {
    if let Some(instructions) = instructions {
        result["instructions"] = instructions.into();
    }
    result
}

fn unexpected(result: &OpResult) -> Error {
    Error::new(-32603, format!("unexpected reply from kagan: {result:?}"))
}
