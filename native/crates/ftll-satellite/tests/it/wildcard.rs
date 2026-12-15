//! FTLL's pattern matcher against OpenCode 2.4.6's own: every case in the fixture was computed by
//! OpenCode's `match` function, copied verbatim into `scripts/wildcard-cases.mjs`. FTLL agrees
//! exactly wherever case doesn't matter or only ASCII is involved; elsewhere it may only be
//! stricter, as it folds no non-ASCII letter.

use ftll_satellite::approvals::policy::wildcard;

#[derive(serde::Deserialize)]
struct Case {
    pattern: String,
    input: String,
    #[serde(rename = "ignoreCase")]
    ignore_case: bool,
    matches: bool,
}

#[test]
fn every_case_matches_as_opencodes_matcher_decides() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../fixtures/wildcard-cases.json")).expect("the fixture is JSON");
    let wrong: Vec<String> = cases
        .iter()
        .filter(|case| {
            let ours = wildcard(&case.pattern, &case.input, case.ignore_case);
            let exact = !case.ignore_case || (case.pattern.is_ascii() && case.input.is_ascii());
            if exact {
                ours != case.matches
            } else {
                ours && !case.matches
            }
        })
        .map(|case| {
            format!(
                "{:?} on {:?} (ignore case {}): OpenCode says {}",
                case.pattern, case.input, case.ignore_case, case.matches
            )
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} cases differ:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
    assert!(cases.len() > 5000);
}

#[test]
fn non_ascii_letters_never_fold() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../fixtures/wildcard-cases.json")).expect("the fixture is JSON");
    let stricter = cases
        .iter()
        .filter(|case| case.matches && !wildcard(&case.pattern, &case.input, case.ignore_case))
        .count();
    println!("{stricter} cases where OpenCode folds a non-ASCII letter and FTLL doesn't");
    assert!(
        stricter > 0,
        "the fixture holds non-ASCII folds, so the rule above is exercised"
    );
}
