use lazyframe::ffmpeg::runner::{ProgressParser, compute_fraction};

#[test]
fn parses_progress_block_and_na_values() {
    let mut p = ProgressParser::default();
    assert!(p.feed_line("frame=120").is_none());
    assert!(p.feed_line("fps=N/A").is_none());
    assert!(p.feed_line("total_size=N/A").is_none());
    assert!(p.feed_line("out_time_us=5000000").is_none());
    assert!(p.feed_line("speed=4.2x").is_none());
    let snap = p.feed_line("progress=continue").expect("snap");
    assert_eq!(snap.out_time_us, Some(5_000_000));
    assert_eq!(snap.speed.as_deref(), Some("4.2x"));
    assert!(snap.fps.is_none());
    assert!(snap.total_size.is_none());
    assert!(!snap.ended);
}

#[test]
fn prefers_out_time_us_over_out_time_ms() {
    let mut p = ProgressParser::default();
    p.feed_line("out_time_ms=1000000");
    p.feed_line("out_time_us=2500000");
    let snap = p.feed_line("progress=end").expect("snap");
    assert_eq!(snap.out_time_us, Some(2_500_000));
    assert!(snap.ended);
}

#[test]
fn two_pass_fraction_weights_correctly() {
    let p1 = compute_fraction(0.0, 0.5, Some(5_000_000), 10.0);
    assert!((p1 - 0.25).abs() < 0.001);
    let p2 = compute_fraction(0.5, 0.5, Some(10_000_000), 10.0);
    assert!((p2 - 1.0).abs() < 0.001);
}
