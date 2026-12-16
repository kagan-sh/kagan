use gpui::{Keystroke, Modifiers};
use webview2_com::{
    AcceleratorKeyPressedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, ICoreWebView2Controller,
    },
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_F24, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3,
    VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};

pub(super) fn add_host_key_handler(
    controller: &ICoreWebView2Controller,
    handler: Box<dyn Fn(Keystroke) -> bool>,
) -> Result<(), crate::Error> {
    let event = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: the accelerator event args are live on this UI thread.
        unsafe {
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&raw mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            let mut key = 0u32;
            args.VirtualKey(&raw mut key)?;
            if let Some(keystroke) = keystroke(key)
                && handler(keystroke)
            {
                args.SetHandled(true)?;
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the controller is live on this UI thread and AddRefs the handler.
    unsafe {
        controller
            .add_AcceleratorKeyPressed(&event, &raw mut token)
            .map_err(crate::Error::io)
    }
}

pub(super) fn keystroke(vk: u32) -> Option<Keystroke> {
    let key = key_name(u16::try_from(vk).ok()?)?;
    Some(Keystroke {
        modifiers: modifiers(),
        key,
        key_char: None,
    })
}

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState reads the calling thread's keyboard state for a virtual key.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

fn modifiers() -> Modifiers {
    Modifiers {
        control: held(VK_CONTROL),
        alt: held(VK_MENU),
        shift: held(VK_SHIFT),
        platform: held(VK_LWIN) || held(VK_RWIN),
        function: false,
    }
}

fn key_name(vk: u16) -> Option<String> {
    if (0x30..=0x39).contains(&vk) {
        return char::from_digit(u32::from(vk - 0x30), 10).map(|key| key.to_string());
    }
    if (0x41..=0x5A).contains(&vk) {
        return u8::try_from(vk + 0x20)
            .ok()
            .map(char::from)
            .map(|key| key.to_string());
    }
    if (VK_F1.0..=VK_F24.0).contains(&vk) {
        return Some(format!("f{}", vk - VK_F1.0 + 1));
    }
    let name = match VIRTUAL_KEY(vk) {
        VK_BACK => "backspace",
        VK_TAB => "tab",
        VK_RETURN => "enter",
        VK_ESCAPE => "escape",
        VK_SPACE => "space",
        VK_PRIOR => "pageup",
        VK_NEXT => "pagedown",
        VK_END => "end",
        VK_HOME => "home",
        VK_LEFT => "left",
        VK_UP => "up",
        VK_RIGHT => "right",
        VK_DOWN => "down",
        VK_INSERT => "insert",
        VK_DELETE => "delete",
        VK_OEM_1 => ";",
        VK_OEM_PLUS => "=",
        VK_OEM_COMMA => ",",
        VK_OEM_MINUS => "-",
        VK_OEM_PERIOD => ".",
        VK_OEM_2 => "/",
        VK_OEM_3 => "`",
        VK_OEM_4 => "[",
        VK_OEM_5 => "\\",
        VK_OEM_6 => "]",
        VK_OEM_7 => "'",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::key_name;

    #[test]
    fn virtual_keys_become_gpui_names() {
        assert_eq!(key_name(0x4e).as_deref(), Some("n"));
        assert_eq!(key_name(0xdb).as_deref(), Some("["));
        assert_eq!(key_name(0x70).as_deref(), Some("f1"));
        assert_eq!(key_name(0x0d).as_deref(), Some("enter"));
        assert_eq!(key_name(0x01), None);
    }
}
