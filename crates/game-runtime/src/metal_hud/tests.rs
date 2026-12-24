use super::*;

#[test]
fn the_visible_hud_needs_no_frame_logging() {
    assert!(environment().contains(&("MTL_HUD_ENABLED", "1")));
    assert!(
        !environment()
            .iter()
            .any(|(name, _)| *name == "MTL_HUD_LOG_ENABLED")
    );
}

#[test]
fn a_report_drops_every_line_the_frames_come_from() {
    let probe = include_str!("probe-60fps.log");
    assert!(probe.contains("metal-HUD:"));
    assert!(!without_frame_lines(probe).contains("metal-HUD:"));
    assert_eq!(
        without_frame_lines("a\n\nmetal-HUD:x\nb\r\nmetal-HUD: 1\n"),
        "a\n\nb\r\n"
    );
}
