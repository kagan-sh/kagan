mod child;
pub(crate) use inner::helper;

#[cfg(unix)]
fn unix_only() {
    helper();
}
