use lazyframe::timecode::{format_ffmpeg, format_filename, format_precise, format_short, parse};

#[test]
fn formats_short_and_precise() {
    assert_eq!(format_short(83.0), "01:23");
    assert_eq!(format_short(3723.0), "01:02:03");
    assert_eq!(format_precise(14.2), "00:14.20");
    assert_eq!(format_filename(65.5), "00h01m05s50");
    assert_eq!(format_ffmpeg(14.2), "14.200");
}

#[test]
fn parse_round_trip_and_reject_garbage() {
    assert!((parse("42.5").expect("ok") - 42.5).abs() < 0.001);
    assert!((parse("01:30").expect("ok") - 90.0).abs() < 0.001);
    assert!((parse("01:02:03.5").expect("ok") - 3723.5).abs() < 0.001);
    assert!(parse("").is_err());
    assert!(parse("01:75").is_err());
    assert!(parse("-5").is_err());
    assert!(parse("abc").is_err());
}
