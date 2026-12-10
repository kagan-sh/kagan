#[cfg(unix)]
fn the_chosen_card() -> u8 {
    crate::colors::brand_color()
}
