use super::Token;

#[cfg(unix)]
fn make() -> Token {
    Token(1)
}

fn take(_: Token) -> Token {
    todo!()
}
