use super::*;
use crate::error::Error;

#[test]
fn adr0152_i2_a_request_ends_the_work_even_when_its_error_is_dropped() {
    let result = listen(
        || true,
        || {
            assert!(check().is_err());
            // As a caller that takes a missing value for an error does.
            Ok(check().ok())
        },
    );
    assert_eq!(result.unwrap_err().to_string(), "stopped by the host");
    assert!(check().is_ok(), "the request ends with the work");
}

#[test]
fn adr0152_i2_a_stop_wins_over_another_error() {
    let result: Result<()> = listen(
        || true,
        || {
            requested();
            Err(Error::new("unsupported"))
        },
    );
    assert_eq!(result.unwrap_err().to_string(), "stopped by the host");
}

#[test]
fn adr0152_i3_a_value_that_is_kept_is_made_without_asking() {
    let result = listen(
        || true,
        || {
            assert!(finish(|| check().is_ok()));
            Ok(())
        },
    );
    assert!(result.is_ok());
}

#[test]
fn adr0152_i4_nothing_is_asked_without_a_host_that_listens() {
    assert!(!requested());
    assert!(check().is_ok());
}
