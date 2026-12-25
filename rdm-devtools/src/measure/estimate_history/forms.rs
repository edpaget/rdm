//! Which form of request a model is asked in, and the prompts of a study in
//! that form.
//!
//! The choice stands apart from [`local_scorer`](super::local_scorer), which knows
//! neither form, so that a program that asks one kind of model needs no code
//! for the other.

use std::collections::BTreeMap;

use super::corpus::{CorpusItem, PlanRound};
use super::decide::Decide;
use super::generate::Generate;
use super::local_scorer::RequestForm;
use super::prompt::{self, EstimatorPrompt};
use super::scorer::{Input, Review};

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

/// The form whose prompts have these hashes, by target; `None` when the
/// wording has changed since.
#[must_use]
pub fn form_with(prompt_hashes: &BTreeMap<String, String>) -> Option<Box<dyn RequestForm>> {
    let forms: [Box<dyn RequestForm>; 2] = [Box::new(Generate::default()), Box::new(Decide)];
    forms
        .into_iter()
        .find(|form| form.prompt_hashes() == *prompt_hashes)
}

/// The prompts of a form, for [`build_prompts`](prompt::build_prompts).
#[derive(Debug, Clone, Copy)]
pub struct FormPrompt<'a> {
    /// The form.
    pub form: &'a dyn RequestForm,
    /// The longest input it shows, in characters.
    pub max_input_chars: usize,
}

impl EstimatorPrompt for FormPrompt<'_> {
    fn body_prompt(&mut self, body: &str) -> Result<String, String> {
        Ok(self.form.prompt(&Input::Body(body), self.max_input_chars))
    }

    fn plan_prompt(&mut self, plan: &str, rounds: &[PlanRound]) -> Result<Option<String>, String> {
        let reviews = reviews(rounds);
        let input = Input::Plan { plan, reviews };
        Ok(Some(self.form.prompt(&input, self.max_input_chars)))
    }
}

/// What a prompt that was built from `input` shows of `item`; `None` for the
/// plan of an item without one.
#[must_use]
pub fn input_of(item: &CorpusItem, input: prompt::Input) -> Option<Input<'_>> {
    match input {
        prompt::Input::Body => Some(Input::Body(&item.pre_dispatch_body)),
        prompt::Input::Plan => item.plan.as_ref().map(|plan| Input::Plan {
            plan: &plan.body,
            reviews: reviews(&item.plan_rounds),
        }),
    }
}

fn reviews(rounds: &[PlanRound]) -> Vec<Review> {
    let review = |r: &PlanRound| Review {
        id: r.review.clone(),
        submitted: Some(r.submitted),
        verdict: Some(r.verdict.to_string()),
        summary: r.summary.clone(),
        comments: r.comments.clone(),
    };
    rounds.iter().map(review).collect()
}
