#[rustfmt::skip]
pub(super) const TRUE_FALSE: &[&str] = &[
    "false", "true",
];

#[rustfmt::skip]
pub(super) const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "final", "fn", "for", "if", "impl", "in", "let", "loop",
    "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return", "self",
    "static", "struct", "super", "trait", "try", "type", "typeof", "unsafe", "unsized", "use",
    "virtual", "where", "while", "yield",
];

#[rustfmt::skip]
pub(super) const RUST_TYPES: &[&str] = &[
    "Box", "Option", "Result", "Self", "String", "Vec", "bool", "char", "f32", "f64", "i128", "i16",
    "i32", "i64", "i8", "isize", "str", "u128", "u16", "u32", "u64", "u8", "usize",
];

#[rustfmt::skip]
pub(super) const JS_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger",
    "default", "delete", "do", "else", "enum", "export", "extends", "finally", "for", "from",
    "function", "get", "if", "implements", "import", "in", "instanceof", "interface", "let", "new",
    "of", "package", "private", "protected", "public", "return", "set", "static", "super", "switch",
    "throw", "try", "typeof", "var", "void", "while", "with", "yield",
];

#[rustfmt::skip]
pub(super) const JS_CONSTANTS: &[&str] = &[
    "Infinity", "NaN", "false", "null", "true", "undefined",
];

#[rustfmt::skip]
pub(super) const JS_BUILTINS: &[&str] = &[
    "Array", "Boolean", "Date", "Error", "JSON", "Map", "Math", "Number", "Object", "Promise",
    "RegExp", "Set", "String", "Symbol", "WeakMap", "WeakSet", "console", "document", "globalThis",
    "module", "process", "require", "window",
];

#[rustfmt::skip]
pub(super) const TS_KEYWORDS: &[&str] = &[
    "abstract", "as", "asserts", "async", "await", "break", "case", "catch", "class", "const",
    "continue", "debugger", "declare", "default", "delete", "do", "else", "enum", "export",
    "extends", "finally", "for", "from", "function", "get", "if", "implements", "import", "in",
    "infer", "instanceof", "interface", "is", "keyof", "let", "module", "namespace", "new", "of",
    "override", "package", "private", "protected", "public", "readonly", "require", "return",
    "satisfies", "set", "static", "super", "switch", "throw", "try", "type", "typeof", "unique",
    "var", "void", "while", "with", "yield",
];

#[rustfmt::skip]
pub(super) const TS_TYPES: &[&str] = &[
    "Array", "BigInt", "Boolean", "Date", "Error", "Function", "Map", "Number", "Object", "Promise",
    "Record", "RegExp", "Set", "String", "Symbol", "any", "bigint", "boolean", "never", "number",
    "object", "string", "symbol", "unknown", "void",
];

#[rustfmt::skip]
pub(super) const TS_BUILTINS: &[&str] = &[
    "Array", "Boolean", "Date", "Error", "JSON", "Map", "Math", "Number", "Object", "Promise",
    "RegExp", "Set", "String", "Symbol", "WeakMap", "WeakSet", "console", "document", "globalThis",
    "module", "process", "require", "window",
];

#[rustfmt::skip]
pub(super) const PYTHON_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

#[rustfmt::skip]
pub(super) const PYTHON_TYPES: &[&str] = &[
    "Any", "Callable", "Dict", "Iterable", "List", "Optional", "Sequence", "Set", "Tuple", "Union",
    "bool", "bytes", "dict", "float", "frozenset", "int", "list", "object", "set", "str", "tuple",
];

#[rustfmt::skip]
pub(super) const PYTHON_CONSTANTS: &[&str] = &[
    "Ellipsis", "False", "None", "NotImplemented", "True", "__file__", "__name__",
];

#[rustfmt::skip]
pub(super) const PYTHON_BUILTINS: &[&str] = &[
    "abs", "all", "any", "ascii", "bin", "bool", "bytearray", "bytes", "callable", "chr",
    "classmethod", "compile", "complex", "delattr", "dict", "dir", "divmod", "enumerate", "eval",
    "exec", "filter", "float", "format", "frozenset", "getattr", "globals", "hasattr", "hash",
    "help", "hex", "id", "input", "int", "isinstance", "issubclass", "iter", "len", "list",
    "locals", "map", "max", "memoryview", "min", "next", "object", "oct", "open", "ord", "pow",
    "print", "property", "range", "repr", "reversed", "round", "set", "setattr", "slice", "sorted",
    "staticmethod", "str", "sum", "super", "tuple", "type", "vars", "zip",
];

#[rustfmt::skip]
pub(super) const SHELL_KEYWORDS: &[&str] = &[
    "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
    "select", "then", "time", "until", "while",
];

#[rustfmt::skip]
pub(super) const SHELL_BUILTINS: &[&str] = &[
    "alias", "break", "builtin", "cd", "command", "continue", "declare", "echo", "eval", "exec",
    "exit", "export", "false", "getopts", "hash", "kill", "let", "local", "printf", "pwd", "read",
    "readonly", "return", "set", "shift", "source", "test", "times", "trap", "true", "type",
    "typeset", "ulimit", "umask", "unalias", "unset", "wait",
];

#[rustfmt::skip]
pub(super) const CMAKE_KEYWORDS: &[&str] = &[
    "block", "break", "cmake_minimum_required", "continue", "else", "elseif", "endblock",
    "endforeach", "endfunction", "endif", "endmacro", "endwhile", "foreach", "function", "if",
    "include", "macro", "message", "project", "return", "set", "unset", "while",
];

#[rustfmt::skip]
pub(super) const CMAKE_BUILTINS: &[&str] = &[];

#[rustfmt::skip]
pub(super) const C_KEYWORDS: &[&str] = &[
    "_Alignas", "_Alignof", "_Atomic", "_Bool", "_Complex", "_Generic", "_Imaginary", "_Noreturn",
    "_Static_assert", "_Thread_local", "auto", "break", "case", "char", "const", "continue",
    "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if", "inline",
    "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static",
    "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while",
];

#[rustfmt::skip]
pub(super) const C_TYPES: &[&str] = &[
    "bool", "char", "double", "float", "int", "int16_t", "int32_t", "int64_t", "int8_t", "long",
    "short", "signed", "size_t", "ssize_t", "uint16_t", "uint32_t", "uint64_t", "uint8_t",
    "unsigned", "void",
];

#[rustfmt::skip]
pub(super) const C_CONSTANTS: &[&str] = &[
    "NULL", "false", "true",
];

#[rustfmt::skip]
pub(super) const CPP_KEYWORDS: &[&str] = &[
    "alignas", "alignof", "and", "and_eq", "asm", "auto", "bitand", "bitor", "break", "case",
    "catch", "class", "co_await", "co_return", "co_yield", "compl", "concept", "const",
    "const_cast", "consteval", "constexpr", "constinit", "continue", "decltype", "default",
    "delete", "do", "dynamic_cast", "else", "enum", "explicit", "export", "extern", "false", "for",
    "friend", "goto", "if", "inline", "mutable", "namespace", "new", "noexcept", "not", "not_eq",
    "nullptr", "operator", "or", "or_eq", "private", "protected", "public", "register",
    "reinterpret_cast", "requires", "return", "sizeof", "static", "static_assert", "static_cast",
    "struct", "switch", "template", "this", "thread_local", "throw", "true", "try", "typedef",
    "typeid", "typename", "union", "using", "virtual", "volatile", "while", "xor", "xor_eq",
];

#[rustfmt::skip]
pub(super) const CPP_TYPES: &[&str] = &[
    "bool", "char", "double", "float", "int", "int16_t", "int32_t", "int64_t", "int8_t", "long",
    "short", "signed", "size_t", "string", "uint16_t", "uint32_t", "uint64_t", "uint8_t",
    "unsigned", "vector", "void", "wstring",
];

#[rustfmt::skip]
pub(super) const CSHARP_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "base", "break", "case", "catch", "checked", "class",
    "const", "continue", "default", "delegate", "do", "else", "enum", "event", "explicit", "extern",
    "finally", "fixed", "for", "foreach", "goto", "if", "implicit", "in", "interface", "internal",
    "is", "lock", "namespace", "new", "operator", "out", "override", "params", "partial", "private",
    "protected", "public", "readonly", "record", "ref", "required", "return", "sealed", "sizeof",
    "stackalloc", "static", "struct", "switch", "this", "throw", "try", "typeof", "unchecked",
    "unsafe", "using", "virtual", "volatile", "while", "yield",
];

#[rustfmt::skip]
pub(super) const CSHARP_TYPES: &[&str] = &[
    "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint", "nuint",
    "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "var", "void",
];

#[rustfmt::skip]
pub(super) const JAVA_KEYWORDS: &[&str] = &[
    "abstract", "assert", "break", "case", "catch", "class", "const", "continue", "default", "do",
    "else", "enum", "extends", "final", "finally", "for", "goto", "if", "implements", "import",
    "instanceof", "interface", "native", "new", "package", "private", "protected", "public",
    "record", "return", "sealed", "static", "strictfp", "super", "switch", "synchronized", "this",
    "throw", "throws", "transient", "try", "var", "volatile", "while", "yield",
];

#[rustfmt::skip]
pub(super) const JAVA_TYPES: &[&str] = &[
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
];

#[rustfmt::skip]
pub(super) const KOTLIN_KEYWORDS: &[&str] = &[
    "abstract", "actual", "annotation", "as", "break", "by", "catch", "class", "companion", "const",
    "constructor", "continue", "crossinline", "data", "do", "else", "enum", "expect", "external",
    "final", "finally", "for", "fun", "get", "if", "import", "in", "infix", "init", "inline",
    "inner", "interface", "internal", "is", "lateinit", "noinline", "object", "open", "operator",
    "out", "override", "package", "private", "protected", "public", "reified", "return", "sealed",
    "set", "suspend", "tailrec", "this", "throw", "try", "typealias", "typeof", "val", "var",
    "vararg", "when", "where", "while",
];

#[rustfmt::skip]
pub(super) const KOTLIN_TYPES: &[&str] = &[
    "Any", "Array", "Boolean", "Byte", "Char", "Double", "Float", "Int", "List", "Long", "Map",
    "Nothing", "Pair", "Set", "Short", "String", "Triple", "Unit", "boolean", "byte", "char",
    "double", "float", "int", "long", "short",
];

#[rustfmt::skip]
pub(super) const SWIFT_KEYWORDS: &[&str] = &[
    "actor", "as", "associatedtype", "break", "case", "catch", "class", "continue", "default",
    "defer", "deinit", "do", "else", "enum", "extension", "fallthrough", "fileprivate", "for",
    "func", "guard", "if", "import", "in", "init", "inout", "internal", "is", "let", "open",
    "operator", "private", "protocol", "public", "repeat", "rethrows", "return", "some", "static",
    "struct", "subscript", "switch", "throw", "throws", "try", "typealias", "var", "where", "while",
];

#[rustfmt::skip]
pub(super) const SWIFT_TYPES: &[&str] = &[
    "Any", "Array", "Bool", "Character", "Dictionary", "Double", "Float", "Int", "Optional", "Set",
    "String", "UInt", "Void",
];

#[rustfmt::skip]
pub(super) const SWIFT_CONSTANTS: &[&str] = &[
    "false", "nil", "true",
];

#[rustfmt::skip]
pub(super) const ZIG_KEYWORDS: &[&str] = &[
    "align", "allowzero", "and", "anyframe", "anytype", "asm", "async", "await", "break",
    "callconv", "catch", "comptime", "const", "continue", "defer", "else", "enum", "errdefer",
    "error", "export", "extern", "fn", "for", "if", "inline", "linksection", "noalias", "noinline",
    "nosuspend", "opaque", "or", "orelse", "packed", "pub", "resume", "return", "struct", "suspend",
    "switch", "test", "threadlocal", "try", "union", "unreachable", "usingnamespace", "var",
    "volatile", "while",
];

#[rustfmt::skip]
pub(super) const ZIG_TYPES: &[&str] = &[
    "bool", "f128", "f16", "f32", "f64", "f80", "i128", "i16", "i32", "i64", "i8", "isize", "u128",
    "u16", "u32", "u64", "u8", "usize", "void",
];

#[rustfmt::skip]
pub(super) const ZIG_CONSTANTS: &[&str] = &[
    "false", "null", "true", "undefined",
];

#[rustfmt::skip]
pub(super) const GO_KEYWORDS: &[&str] = &[
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for",
    "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return",
    "select", "struct", "switch", "type", "var",
];

#[rustfmt::skip]
pub(super) const GO_TYPES: &[&str] = &[
    "any", "bool", "byte", "complex128", "complex64", "error", "float32", "float64", "int", "int16",
    "int32", "int64", "int8", "rune", "string", "uint", "uint16", "uint32", "uint64", "uint8",
    "uintptr",
];

#[rustfmt::skip]
pub(super) const GO_CONSTANTS: &[&str] = &[
    "false", "iota", "nil", "true",
];

#[rustfmt::skip]
pub(super) const GO_BUILTINS: &[&str] = &[
    "append", "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max",
    "min", "new", "panic", "print", "println", "real", "recover",
];

#[rustfmt::skip]
pub(super) const SCALA_KEYWORDS: &[&str] = &[
    "abstract", "case", "catch", "class", "def", "do", "else", "enum", "export", "extends", "final",
    "finally", "for", "forSome", "given", "if", "implicit", "import", "lazy", "match", "new",
    "object", "opaque", "open", "override", "package", "private", "protected", "return", "sealed",
    "super", "then", "this", "throw", "trait", "transparent", "try", "type", "using", "val", "var",
    "while", "with", "yield",
];

#[rustfmt::skip]
pub(super) const SCALA_TYPES: &[&str] = &[
    "Any", "AnyRef", "AnyVal", "Boolean", "Byte", "Char", "Double", "Float", "Int", "List", "Long",
    "Map", "Nothing", "Option", "Seq", "Set", "Short", "String", "Unit", "Vector", "boolean",
    "byte", "char", "double", "float", "int", "long", "short",
];

#[rustfmt::skip]
pub(super) const PHP_KEYWORDS: &[&str] = &[
    "abstract", "and", "array", "as", "break", "callable", "case", "catch", "class", "clone",
    "const", "continue", "declare", "default", "do", "echo", "else", "elseif", "empty",
    "enddeclare", "endfor", "endforeach", "endif", "endswitch", "endwhile", "enum", "extends",
    "final", "finally", "fn", "for", "foreach", "function", "global", "goto", "if", "implements",
    "include", "include_once", "instanceof", "insteadof", "interface", "isset", "list", "match",
    "namespace", "new", "or", "print", "private", "protected", "public", "readonly", "require",
    "require_once", "return", "static", "switch", "throw", "trait", "try", "unset", "use", "var",
    "while", "xor", "yield",
];

#[rustfmt::skip]
pub(super) const PHP_TYPES: &[&str] = &[
    "array", "bool", "callable", "float", "int", "iterable", "mixed", "object", "string", "void",
];

#[rustfmt::skip]
pub(super) const PHP_CONSTANTS: &[&str] = &[
    "NULL", "false", "null", "true",
];

#[rustfmt::skip]
pub(super) const PROTO_KEYWORDS: &[&str] = &[
    "edition", "enum", "extend", "extensions", "import", "map", "message", "oneof", "option",
    "optional", "package", "public", "repeated", "required", "reserved", "returns", "rpc",
    "service", "stream", "syntax", "to", "weak",
];

#[rustfmt::skip]
pub(super) const PROTO_TYPES: &[&str] = &[
    "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
    "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
];

#[rustfmt::skip]
pub(super) const GRAPHQL_KEYWORDS: &[&str] = &[
    "directive", "enum", "extend", "fragment", "implements", "input", "interface", "mutation", "on",
    "query", "repeatable", "scalar", "schema", "subscription", "type", "union",
];

#[rustfmt::skip]
pub(super) const GRAPHQL_TYPES: &[&str] = &[
    "Boolean", "Float", "ID", "Int", "String",
];

#[rustfmt::skip]
pub(super) const GRAPHQL_CONSTANTS: &[&str] = &[
    "false", "null", "true",
];

#[rustfmt::skip]
pub(super) const RUBY_KEYWORDS: &[&str] = &[
    "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif",
    "end", "ensure", "for", "if", "in", "module", "next", "not", "or", "redo", "rescue", "retry",
    "return", "self", "super", "then", "undef", "unless", "until", "when", "while", "yield",
];

#[rustfmt::skip]
pub(super) const RUBY_TYPES: &[&str] = &[
    "Array", "Hash", "Integer", "String", "Symbol",
];

#[rustfmt::skip]
pub(super) const RUBY_CONSTANTS: &[&str] = &[
    "false", "nil", "true",
];

#[rustfmt::skip]
pub(super) const RUBY_BUILTINS: &[&str] = &[
    "abort", "at_exit", "attr_accessor", "attr_reader", "attr_writer", "catch", "eval", "exit",
    "fail", "format", "gets", "lambda", "load", "loop", "open", "p", "print", "printf", "proc",
    "puts", "raise", "rand", "readline", "require", "require_relative", "select", "sleep",
    "sprintf", "throw", "warn",
];

#[rustfmt::skip]
pub(super) const ELIXIR_KEYWORDS: &[&str] = &[
    "after", "and", "catch", "cond", "def", "defdelegate", "defexception", "defguard", "defguardp",
    "defimpl", "defmacro", "defmacrop", "defmodule", "defoverridable", "defp", "defprotocol",
    "defstruct", "do", "else", "end", "fn", "for", "if", "import", "in", "not", "or", "quote",
    "raise", "receive", "require", "reraise", "rescue", "try", "unless", "unquote", "use", "when",
    "with",
];

#[rustfmt::skip]
pub(super) const ELIXIR_TYPES: &[&str] = &[
    "Atom", "Float", "Function", "Integer", "List", "Map", "Nil", "PID", "Port", "Reference",
    "String", "Tuple",
];

#[rustfmt::skip]
pub(super) const ELIXIR_CONSTANTS: &[&str] = &[
    "false", "nil", "true",
];

#[rustfmt::skip]
pub(super) const ELIXIR_BUILTINS: &[&str] = &[
    "byte_size", "div", "elem", "hd", "is_atom", "is_binary", "is_boolean", "is_float",
    "is_function", "is_integer", "is_list", "is_map", "is_nil", "is_number", "is_pid", "is_tuple",
    "length", "map_size", "max", "min", "node", "rem", "round", "self", "send", "spawn", "tl",
    "trunc", "tuple_size",
];

#[rustfmt::skip]
pub(super) const LUA_KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local",
    "not", "or", "repeat", "return", "then", "until", "while",
];

#[rustfmt::skip]
pub(super) const LUA_CONSTANTS: &[&str] = &[
    "false", "nil", "true",
];

#[rustfmt::skip]
pub(super) const LUA_BUILTINS: &[&str] = &[
    "assert", "collectgarbage", "dofile", "error", "getmetatable", "ipairs", "load", "loadfile",
    "next", "pairs", "pcall", "print", "rawequal", "rawget", "rawlen", "rawset", "require",
    "select", "setmetatable", "tonumber", "tostring", "type", "xpcall",
];

#[rustfmt::skip]
pub(super) const SQL_KEYWORDS: &[&str] = &[
    "add", "all", "alter", "and", "any", "as", "asc", "begin", "between", "by", "case", "cast",
    "check", "column", "commit", "constraint", "create", "cross", "database", "default", "delete",
    "desc", "distinct", "drop", "else", "end", "except", "exists", "explain", "fetch", "foreign",
    "from", "full", "group", "having", "if", "in", "index", "inner", "insert", "intersect", "into",
    "is", "join", "key", "left", "like", "limit", "not", "offset", "on", "or", "order", "outer",
    "over", "partition", "primary", "references", "returning", "right", "rollback", "select", "set",
    "table", "then", "union", "unique", "update", "using", "values", "view", "when", "where",
    "with",
];

#[rustfmt::skip]
pub(super) const SQL_TYPES: &[&str] = &[
    "bigint", "blob", "bool", "boolean", "char", "date", "decimal", "double", "float", "int",
    "integer", "json", "jsonb", "numeric", "real", "serial", "smallint", "text", "time",
    "timestamp", "uuid", "varchar",
];

#[rustfmt::skip]
pub(super) const SQL_CONSTANTS: &[&str] = &[
    "false", "null", "true",
];

#[rustfmt::skip]
pub(super) const SQL_BUILTINS: &[&str] = &[
    "avg", "coalesce", "count", "current_date", "current_timestamp", "length", "lower", "max",
    "min", "now", "nullif", "round", "sum", "upper",
];

#[rustfmt::skip]
pub(super) const YAML_CONSTANTS: &[&str] = &[
    "False", "N", "NULL", "No", "None", "OFF", "ON", "Off", "On", "TRUE", "True", "Y", "YES", "Yes",
    "false", "n", "no", "null", "off", "on", "true", "y", "yes", "~",
];

#[rustfmt::skip]
pub(super) const CSS_CONSTANTS: &[&str] = &[
    "auto", "inherit", "initial", "none", "revert", "unset",
];

#[rustfmt::skip]
pub(super) const MAKE_KEYWORDS: &[&str] = &[
    "define", "else", "endef", "endif", "export", "ifdef", "ifeq", "ifndef", "ifneq", "include",
    "override", "unexport", "vpath",
];
