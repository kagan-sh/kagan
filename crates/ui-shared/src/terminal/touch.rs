use gpui::Pixels;

#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollSteps {
    rest: Pixels,
}

impl ScrollSteps {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lines(&mut self, delta: Pixels, cell_height: Pixels) -> i32 {
        if cell_height <= gpui::px(0.) {
            return 0;
        }
        let mut rest = self.rest + delta;
        let mut lines = 0_i32;
        while rest >= cell_height {
            rest -= cell_height;
            lines += 1;
        }
        while rest <= -cell_height {
            rest += cell_height;
            lines -= 1;
        }
        self.rest = rest;
        lines
    }

    pub fn touch(&mut self, delta: Pixels, cell_height: Pixels) -> i32 {
        self.lines(delta, cell_height)
    }
}

#[cfg(test)]
#[path = "touch_test.rs"]
mod tests;
