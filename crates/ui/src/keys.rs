use gpui::{Keystroke, Modifiers, OperatingSystem};
use kg_domain::KeyPlatform;

pub(crate) fn os(platform: KeyPlatform) -> OperatingSystem {
    match platform {
        KeyPlatform::Mac => OperatingSystem::Mac,
        KeyPlatform::Windows => OperatingSystem::Windows,
        KeyPlatform::Linux => OperatingSystem::Linux,
    }
}

pub(crate) fn host_os() -> OperatingSystem {
    os(KeyPlatform::host())
}

fn convert(key: kg_domain::Keystroke) -> Keystroke {
    Keystroke {
        modifiers: Modifiers {
            control: key.modifiers.control,
            alt: key.modifiers.alt,
            shift: key.modifiers.shift,
            platform: key.modifiers.platform,
            function: key.modifiers.function,
        },
        key: key.key,
        key_char: key.key_char,
    }
}

pub(crate) fn parse_key(key: &str) -> Result<Keystroke, String> {
    kg_domain::parse_key(key)
        .map(convert)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
pub(crate) fn parse_chord(key: &str, platform: KeyPlatform) -> Result<Keystroke, String> {
    kg_domain::parse_chord(key, platform)
        .map(convert)
        .map_err(|error| error.to_string())
}
