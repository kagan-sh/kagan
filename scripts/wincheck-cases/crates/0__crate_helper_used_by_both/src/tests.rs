fn the_chosen_card() -> u8 {
    crate::colors::brand_color()
}

#[cfg(unix)]
fn the_chosen_row() -> u8 {
    crate::colors::brand_color()
}
