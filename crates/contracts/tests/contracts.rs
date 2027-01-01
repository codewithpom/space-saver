use contracts::{fake::*, *};

#[test]
fn frames_round_trip_and_reject_huge_lengths() {
    let mut buf = Vec::new();
    for ev in fake_scan() {
        write_frame(&mut buf, &HelperReply::Event(ev)).unwrap();
    }
    let mut r = &buf[..];
    for ev in fake_scan() {
        assert_eq!(read_frame::<HelperReply>(&mut r).unwrap(), HelperReply::Event(ev));
    }
    let mut bad = &u32::MAX.to_le_bytes()[..];
    assert!(read_frame::<HelperReply>(&mut bad).is_err());
}

#[test]
fn local_recipes_are_never_safe() {
    let mut r: Recipe = serde_json::from_str(r#"{"id":"x","name":"x","summary":"x","tier":"safe","restore":"x","origin":"built_in"}"#).unwrap();
    assert_eq!(r.origin, RecipeOrigin::Local, "a recipe file cannot claim to be built in");
    assert_eq!(r.effective_tier(), Tier::Review);
    r.origin = RecipeOrigin::BuiltIn;
    assert_eq!(r.effective_tier(), Tier::Safe);
}

#[test]
fn age_buckets() {
    let at = |d: i64| AgeBucket::of(Some(NOW - d * DAY), NOW);
    assert_eq!([at(0), at(29), at(30), at(181), at(182), at(364), at(365)], [
        AgeBucket::Recent, AgeBucket::Recent, AgeBucket::Months, AgeBucket::Months,
        AgeBucket::HalfYear, AgeBucket::HalfYear, AgeBucket::Year]);
    assert_eq!(AgeBucket::of(None, NOW), AgeBucket::Recent);
}
