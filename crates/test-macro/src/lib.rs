#![forbid(unsafe_code)]

use proc_macro::{Delimiter, Group, TokenStream, TokenTree};

#[proc_macro_attribute]
pub fn kg_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand(&attr, item) {
        Ok(tokens) => tokens,
        Err(message) => format!("compile_error!({message:?});")
            .parse()
            .unwrap_or_default(),
    }
}

fn expand(attr: &TokenStream, item: TokenStream) -> Result<TokenStream, String> {
    let tokens: Vec<TokenTree> = item.into_iter().collect();
    let mut index = 0;
    let mut out = TokenStream::new();
    while index + 1 < tokens.len() {
        let is_hash = matches!(&tokens[index], TokenTree::Punct(p) if p.as_char() == '#');
        let is_bracket = matches!(&tokens[index + 1], TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket);
        if !(is_hash && is_bracket) {
            break;
        }
        out.extend(tokens[index..index + 2].iter().cloned());
        index += 2;
    }
    let is_async =
        matches!(tokens.get(index), Some(TokenTree::Ident(id)) if id.to_string() == "async");
    if is_async {
        index += 1;
    }
    if !matches!(tokens.get(index), Some(TokenTree::Ident(id)) if id.to_string() == "fn") {
        return Err("kg_test must attribute a function".into());
    }
    index += 1;
    let name = match tokens.get(index) {
        Some(TokenTree::Ident(id)) => id.clone(),
        _ => return Err("kg_test needs a function name".into()),
    };
    index += 1;
    let params = loop {
        match tokens.get(index) {
            Some(token @ TokenTree::Group(group))
                if group.delimiter() == Delimiter::Parenthesis =>
            {
                break token.clone();
            }
            Some(_) => index += 1,
            None => return Err("kg_test needs a parameter list".into()),
        }
    };
    let body = tokens
        .iter()
        .rev()
        .find_map(|token| match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(token.clone()),
            _ => None,
        })
        .ok_or("kg_test needs a body")?;
    let param = match params {
        TokenTree::Group(ref group) => group
            .stream()
            .into_iter()
            .find_map(|token| match token {
                TokenTree::Ident(id) => Some(id),
                _ => None,
            })
            .ok_or("kg_test needs a parameter")?,
        _ => unreachable!(),
    };
    let iterations = parse_iterations(attr)?;
    let async_kw: TokenStream = if is_async {
        "async".parse().unwrap_or_default()
    } else {
        TokenStream::new()
    };
    let mut inner = async_kw;
    inner.extend("fn __inner".parse::<TokenStream>().unwrap_or_default());
    inner.extend(std::iter::once(params));
    inner.extend(std::iter::once(body));
    let run = if is_async {
        format!(
            "let mut {param} = crate::tests::test_support::TestAppContext::new(); \
             let runner = {param}.clone(); let future = __inner(&mut {param}); \
             crate::tests::test_support::block_on(&runner, future);"
        )
    } else {
        format!(
            "let mut {param} = crate::tests::test_support::TestAppContext::new(); \
             __inner(&mut {param});"
        )
    };
    let run = match iterations {
        Some(count) => format!("for _ in 0..{count} {{ {run} }}"),
        None => run,
    };
    inner.extend(
        run.parse::<TokenStream>()
            .map_err(|error| error.to_string())?,
    );
    out.extend("#[test]".parse::<TokenStream>().unwrap_or_default());
    out.extend("fn".parse::<TokenStream>().unwrap_or_default());
    out.extend(std::iter::once(TokenTree::Ident(name)));
    out.extend("()".parse::<TokenStream>().unwrap_or_default());
    out.extend(std::iter::once(TokenTree::Group(Group::new(
        Delimiter::Brace,
        inner,
    ))));
    Ok(out)
}

fn parse_iterations(attr: &TokenStream) -> Result<Option<usize>, String> {
    let text = attr.to_string();
    if text.trim().is_empty() {
        return Ok(None);
    }
    text.split('=')
        .nth(1)
        .and_then(|value| value.trim().parse::<usize>().ok())
        .map(Some)
        .ok_or_else(|| "kg_test accepts only iterations = <count>".into())
}
