//! Which form of request a model is asked in.
//!
//! It stands apart from [`local_scorer`](super::local_scorer), which knows
//! neither form, so that a program that asks one kind of model needs no code
//! for the other.

use super::decide::Decide;
use super::generate::Generate;
use super::local_scorer::RequestForm;

/// The form for a model with these `capabilities`, as `/api/show` lists them;
/// `None` for one that neither writes text nor decides.
#[must_use]
pub fn form_of(capabilities: &[String]) -> Option<Box<dyn RequestForm>> {
    let can = |what: &str| capabilities.iter().any(|c| c == what);
    if can("completion") {
        let can_think = can("thinking");
        Some(Box::new(Generate { can_think }))
    } else if can("decision") {
        Some(Box::new(Decide))
    } else {
        None
    }
}
