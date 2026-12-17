//! The optional on-screen Metal HUD. Obelisk does not request frame logs.

pub(crate) const ENABLED: &str = "MTL_HUD_ENABLED";
pub(crate) const DISABLE_MENU_BAR: &str = "MTL_HUD_DISABLE_MENU_BAR";

pub(crate) fn environment() -> [(&'static str, &'static str); 2] {
    [(ENABLED, "1"), (DISABLE_MENU_BAR, "1")]
}

/// Older logs may still contain frame times. Omit those from bug reports.
pub fn without_frame_lines(text: &str) -> String {
    text.split('\n')
        .filter(|line| !line.contains("metal-HUD:"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests;
