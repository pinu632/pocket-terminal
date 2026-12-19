//! Use VTE's parser to retain only an incomplete escape/UTF-8 suffix at checkpoints.
use alacritty_terminal::vte::{Params, Parser, Perform};

#[derive(Default)]
struct Boundary {
    complete: bool,
    execute: bool,
    region: Option<Option<(u16, u16)>>,
}
impl Perform for Boundary {
    fn print(&mut self, _: char) {
        self.complete = true;
    }
    fn execute(&mut self, _: u8) {
        self.execute = true;
    }
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _: bool, action: char) {
        self.complete = true;
        if action == 'r' && intermediates.is_empty() {
            let mut params = params.iter();
            let top = params.next().and_then(|p| p.first()).copied().unwrap_or(0);
            let bottom = params.next().and_then(|p| p.first()).copied().unwrap_or(0);
            self.region = Some(if top == 0 && bottom == 0 {
                None
            } else {
                Some((top, bottom))
            });
        }
    }
    fn esc_dispatch(&mut self, _: &[u8], _: bool, _: u8) {
        self.complete = true;
    }
    fn osc_dispatch(&mut self, _: &[&[u8]], bell: bool) {
        self.complete = bell;
    }
}
pub struct Pending {
    parser: Parser,
    pub bytes: Vec<u8>,
    pub safe: bool,
    pub region: Option<(u16, u16)>,
}
impl Pending {
    pub fn new() -> Self {
        Self {
            parser: Parser::new(),
            bytes: Vec::new(),
            safe: true,
            region: None,
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        if self.bytes.is_empty() && bytes.iter().all(|byte| byte.is_ascii() && *byte != 27) {
            return;
        }
        for &byte in bytes {
            self.bytes.push(byte);
            let mut boundary = Boundary::default();
            self.parser.advance(&mut boundary, &[byte]);
            if let Some(region) = boundary.region {
                self.region = region;
            }
            if boundary.complete || (boundary.execute && self.bytes.len() == 1) {
                self.bytes.clear();
                self.safe = true;
            } else if boundary.execute || self.bytes.len() > 64 * 1024 {
                self.safe = false;
                self.bytes.truncate(64 * 1024);
            }
        }
    }
}
