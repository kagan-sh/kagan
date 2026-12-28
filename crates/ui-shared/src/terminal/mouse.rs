use gpui::Modifiers;
use kg_domain::{Motion, Mouse};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Press,
    Release,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub column: u16,
    pub row: u16,
}

impl Button {
    fn code(self) -> u16 {
        match self {
            Self::Left => 0,
            Self::Middle => 1,
            Self::Right => 2,
            Self::WheelUp => 64,
            Self::WheelDown => 65,
        }
    }
}

pub fn report(
    button: Option<Button>,
    phase: Phase,
    spot: Spot,
    mods: Modifiers,
    mouse: Mouse,
) -> Option<Vec<u8>> {
    let mut code = match phase {
        Phase::Release if !mouse.sgr => 3,
        Phase::Press | Phase::Release => button?.code(),
        Phase::Move => {
            if mouse.motion == Motion::Click || (button.is_none() && mouse.motion == Motion::Drag) {
                return None;
            }
            button.map_or(3, Button::code) + 32
        }
    };
    if mods.alt {
        code += 8;
    }
    if mods.control {
        code += 16;
    }
    let (column, row) = (spot.column + 1, spot.row + 1);
    if mouse.sgr {
        let last = if phase == Phase::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{column};{row}{last}").into_bytes());
    }
    let byte = |value: u16| u8::try_from(value + 32).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        byte(code)?,
        byte(column)?,
        byte(row)?,
    ])
}

#[cfg(test)]
mod tests;
