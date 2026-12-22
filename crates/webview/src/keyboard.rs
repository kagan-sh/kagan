#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub(crate) fn unshifted_char(key: char) -> char {
    match key {
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        key if key.is_ascii_uppercase() => key.to_ascii_lowercase(),
        key => key,
    }
}
