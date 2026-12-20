//! The exit code a connection reports for a status above `i32::MAX`.

use super::super::transport::exit_code;
use kg_terminal::Exit;

#[test]
fn a_status_above_i32_max_keeps_its_number() {
    assert_eq!(exit_code(-1_073_741_819), Exit::Code(0xC000_0005));
}
