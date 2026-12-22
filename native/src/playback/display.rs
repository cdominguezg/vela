use std::sync::{Mutex, PoisonError};

use objc2_foundation::{ns_string, NSString};

const IS_ON: u32 = 255;
const SUCCESS: i32 = 0;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    // CFString and NSString are interchangeable.
    fn IOPMAssertionCreateWithName(
        kind: &NSString,
        level: u32,
        reason: &NSString,
        assertion: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion: u32) -> i32;
}

/// Keeps the display on while a channel plays: watching involves no input, which
/// the system takes for an idle user. The system drops it if the process ends.
#[derive(Default)]
pub struct DisplayWake {
    assertion: Mutex<Option<u32>>,
}

impl DisplayWake {
    pub fn set_active(&self, is_active: bool) {
        let mut assertion = self
            .assertion
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match (is_active, *assertion) {
            (true, None) => *assertion = hold(),
            (false, Some(held)) => {
                // SAFETY: the assertion was created here and is released once.
                unsafe { IOPMAssertionRelease(held) };
                *assertion = None;
            }
            _ => {}
        }
    }
}

fn hold() -> Option<u32> {
    let mut assertion = 0;
    // SAFETY: the strings outlive the call, which writes a single integer.
    let status = unsafe {
        IOPMAssertionCreateWithName(
            ns_string!("PreventUserIdleDisplaySleep"),
            IS_ON,
            ns_string!("Vela is playing a channel"),
            &mut assertion,
        )
    };
    if status != SUCCESS {
        log::warn!("Cannot keep the display on: error {status}");
        return None;
    }
    Some(assertion)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    fn is_held() -> bool {
        let output = Command::new("pmset")
            .args(["-g", "assertions"])
            .output()
            .expect("pmset");
        let process = format!("pid {}(", std::process::id());
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.contains(&process) && line.contains("PreventUserIdleDisplaySleep"))
    }

    #[test]
    fn the_display_is_kept_on_only_while_active() {
        let display = DisplayWake::default();

        display.set_active(true);
        display.set_active(true);
        assert!(is_held());

        display.set_active(false);
        assert!(!is_held());
    }
}
