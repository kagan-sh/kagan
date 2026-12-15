include!("languages/words.rs");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Code,
    Rust,
    Js,
    Python,
    Shell,
    Ruby,
    Elixir,
    Lua,
    Sql,
    Json,
    Yaml,
    Toml,
    Markdown,
    Html,
    Css,
    Diff,
    Make,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IdentStyle {
    Pascal,
    Plain,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KeywordMatch {
    Exact,
    IgnoreCase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Features(u8);

impl Features {
    pub(super) const ATTRIBUTES: Self = Self(1);
    pub(super) const PREPROCESSOR: Self = Self(2);
    pub(super) const DOLLAR_VARS: Self = Self(4);
    pub(super) const JSX: Self = Self(8);
    pub(super) const NONE: Self = Self(0);

    pub(super) const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(super) const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

pub(super) struct Spec {
    pub family: Family,
    pub keywords: &'static [&'static str],
    pub types: &'static [&'static str],
    pub constants: &'static [&'static str],
    pub builtins: &'static [&'static str],
    pub line_comments: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    pub number_token: &'static str,
    pub ident_style: IdentStyle,
    pub keyword_match: KeywordMatch,
    pub features: Features,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            family: Family::Code,
            keywords: &[],
            types: &[],
            constants: &[],
            builtins: &[],
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            number_token: "number",
            ident_style: IdentStyle::Pascal,
            keyword_match: KeywordMatch::Exact,
            features: Features::NONE,
        }
    }
}

#[cfg(test)]
#[rustfmt::skip]
pub(super) const LANGUAGES: &[&str] = &[
    "astro", "bash", "c", "cmake", "cpp", "csharp", "css", "diff", "ejs", "elixir", "erb", "go",
    "graphql", "html", "java", "javascript", "json", "jsx", "kotlin", "lua", "make", "markdown",
    "php", "proto", "python", "ruby", "rust", "scala", "sql", "svelte", "svg", "swift", "toml",
    "tsx", "typescript", "xml", "yaml", "zig",
];

pub(super) fn spec(language: &str) -> Option<Spec> {
    spec_web(language)
        .or_else(|| spec_compiled(language))
        .or_else(|| spec_scripted(language))
        .or_else(|| spec_data(language))
}

fn spec_web(language: &str) -> Option<Spec> {
    Some(match language {
        "rust" => Spec {
            family: Family::Rust,
            keywords: RUST_KEYWORDS,
            types: RUST_TYPES,
            constants: TRUE_FALSE,
            number_token: "constant.builtin",
            ..Spec::default()
        },
        "javascript" | "jsx" => Spec {
            family: Family::Js,
            keywords: JS_KEYWORDS,
            constants: JS_CONSTANTS,
            builtins: JS_BUILTINS,
            features: Features::ATTRIBUTES.with(Features::JSX),
            ..Spec::default()
        },
        "typescript" => Spec {
            family: Family::Js,
            keywords: TS_KEYWORDS,
            types: TS_TYPES,
            constants: JS_CONSTANTS,
            builtins: TS_BUILTINS,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        "tsx" => Spec {
            family: Family::Js,
            keywords: TS_KEYWORDS,
            types: TS_TYPES,
            constants: JS_CONSTANTS,
            builtins: TS_BUILTINS,
            features: Features::ATTRIBUTES.with(Features::JSX),
            ..Spec::default()
        },
        "graphql" => Spec {
            keywords: GRAPHQL_KEYWORDS,
            types: GRAPHQL_TYPES,
            constants: GRAPHQL_CONSTANTS,
            line_comments: &["#"],
            block_comment: None,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        _ => return None,
    })
}

fn spec_compiled(language: &str) -> Option<Spec> {
    Some(match language {
        "c" => Spec {
            keywords: C_KEYWORDS,
            types: C_TYPES,
            constants: C_CONSTANTS,
            features: Features::PREPROCESSOR,
            ..Spec::default()
        },
        "cpp" => Spec {
            keywords: CPP_KEYWORDS,
            types: CPP_TYPES,
            constants: C_CONSTANTS,
            features: Features::PREPROCESSOR,
            ..Spec::default()
        },
        "csharp" => Spec {
            keywords: CSHARP_KEYWORDS,
            types: CSHARP_TYPES,
            constants: C_CONSTANTS,
            features: Features::PREPROCESSOR.with(Features::ATTRIBUTES),
            ..Spec::default()
        },
        "java" => Spec {
            keywords: JAVA_KEYWORDS,
            types: JAVA_TYPES,
            constants: C_CONSTANTS,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        "kotlin" => Spec {
            keywords: KOTLIN_KEYWORDS,
            types: KOTLIN_TYPES,
            constants: C_CONSTANTS,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        "swift" => Spec {
            keywords: SWIFT_KEYWORDS,
            types: SWIFT_TYPES,
            constants: SWIFT_CONSTANTS,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        "zig" => Spec {
            keywords: ZIG_KEYWORDS,
            types: ZIG_TYPES,
            constants: ZIG_CONSTANTS,
            ..Spec::default()
        },
        "go" => Spec {
            keywords: GO_KEYWORDS,
            types: GO_TYPES,
            constants: GO_CONSTANTS,
            builtins: GO_BUILTINS,
            ..Spec::default()
        },
        "scala" => Spec {
            keywords: SCALA_KEYWORDS,
            types: SCALA_TYPES,
            constants: C_CONSTANTS,
            features: Features::ATTRIBUTES,
            ..Spec::default()
        },
        "php" => Spec {
            keywords: PHP_KEYWORDS,
            types: PHP_TYPES,
            constants: PHP_CONSTANTS,
            line_comments: &["//", "#"],
            features: Features::DOLLAR_VARS,
            ..Spec::default()
        },
        "proto" => Spec {
            keywords: PROTO_KEYWORDS,
            types: PROTO_TYPES,
            constants: TRUE_FALSE,
            ..Spec::default()
        },
        _ => return None,
    })
}

fn spec_scripted(language: &str) -> Option<Spec> {
    Some(match language {
        "python" => Spec {
            family: Family::Python,
            keywords: PYTHON_KEYWORDS,
            types: PYTHON_TYPES,
            constants: PYTHON_CONSTANTS,
            builtins: PYTHON_BUILTINS,
            ..Spec::default()
        },
        "bash" | "cmake" => Spec {
            family: Family::Shell,
            keywords: if language == "cmake" {
                CMAKE_KEYWORDS
            } else {
                SHELL_KEYWORDS
            },
            builtins: if language == "cmake" {
                CMAKE_BUILTINS
            } else {
                SHELL_BUILTINS
            },
            constants: TRUE_FALSE,
            line_comments: &["#"],
            block_comment: None,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "ruby" => Spec {
            family: Family::Ruby,
            keywords: RUBY_KEYWORDS,
            types: RUBY_TYPES,
            constants: RUBY_CONSTANTS,
            builtins: RUBY_BUILTINS,
            ..Spec::default()
        },
        "elixir" => Spec {
            family: Family::Elixir,
            keywords: ELIXIR_KEYWORDS,
            types: ELIXIR_TYPES,
            constants: ELIXIR_CONSTANTS,
            builtins: ELIXIR_BUILTINS,
            line_comments: &["#"],
            block_comment: None,
            ..Spec::default()
        },
        "lua" => Spec {
            family: Family::Lua,
            keywords: LUA_KEYWORDS,
            constants: LUA_CONSTANTS,
            builtins: LUA_BUILTINS,
            line_comments: &["--"],
            block_comment: Some(("--[[", "]]")),
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "sql" => Spec {
            family: Family::Sql,
            keywords: SQL_KEYWORDS,
            types: SQL_TYPES,
            constants: SQL_CONSTANTS,
            builtins: SQL_BUILTINS,
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            keyword_match: KeywordMatch::IgnoreCase,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        _ => return None,
    })
}

fn spec_data(language: &str) -> Option<Spec> {
    Some(match language {
        "json" => Spec {
            family: Family::Json,
            constants: TRUE_FALSE,
            types: &[],
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "yaml" => Spec {
            family: Family::Yaml,
            constants: YAML_CONSTANTS,
            line_comments: &["#"],
            block_comment: None,
            number_token: "number",
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "toml" => Spec {
            family: Family::Toml,
            constants: TRUE_FALSE,
            line_comments: &["#"],
            block_comment: None,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "markdown" => Spec {
            family: Family::Markdown,
            line_comments: &[],
            block_comment: None,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "html" | "xml" | "svg" | "astro" | "svelte" | "erb" | "ejs" => Spec {
            family: Family::Html,
            line_comments: &[],
            block_comment: Some(("<!--", "-->")),
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "css" => Spec {
            family: Family::Css,
            constants: CSS_CONSTANTS,
            line_comments: &[],
            block_comment: Some(("/*", "*/")),
            number_token: "number",
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "diff" => Spec {
            family: Family::Diff,
            line_comments: &[],
            block_comment: None,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        "make" => Spec {
            family: Family::Make,
            keywords: MAKE_KEYWORDS,
            line_comments: &["#"],
            block_comment: None,
            ident_style: IdentStyle::Plain,
            ..Spec::default()
        },
        _ => return None,
    })
}
