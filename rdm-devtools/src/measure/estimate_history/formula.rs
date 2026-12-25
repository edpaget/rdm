//! The estimator's formula: a difficulty from the scores that a scorer model
//! gave an item, and the coefficients file that holds what was fitted.
//!
//! With `x = (score - 3) / 2`,
//!
//! ```text
//! difficulty = a * x(ambiguity) + s * x(subtlety) + v * x(verification) + c * x(coupling)
//! ```
//!
//! where `a`, `s` and `c` are at least 0 and `v` is at most 0. So the
//! difficulty never falls when a text is more ambiguous, more subtle or more
//! coupled, and never rises when its verification is stronger. Three [`Cuts`]
//! turn it into one of the four levels.
//!
//! The coefficients belong to the scorer they were fitted with, and name it
//! ([`ScorerId`]): another model means something else by a 4.

use std::collections::BTreeMap;
use std::fmt;

use rdm_core::model::{Difficulty, Effort};
use serde::{Deserialize, Serialize};

/// The version of the coefficients file this reads and writes.
pub const FORMAT: u32 = 1;

/// The effort an item is rated at. A fit takes the effort an item was given
/// into account, and relative to this one it is nothing.
pub const RATED_AT: Effort = Effort::Medium;

/// `x` to six decimals, which is as exact as anything here is.
#[must_use]
pub fn round6(x: f64) -> f64 {
    // Adding zero turns a negative zero into zero.
    (x * 1e6).round() / 1e6 + 0.0
}

/// One answer of a scorer: a number from 1 to 5, in thousandths.
///
/// Some models give whole numbers and others the mean of what they hold
/// possible. A fixed point keeps both exact: equal scores compare as equal, and
/// are written the same way every time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "f64")]
pub struct Score(u16);

impl Score {
    /// The whole scores, lowest first.
    pub const WHOLE: [Self; 5] = [Self(1000), Self(2000), Self(3000), Self(4000), Self(5000)];

    /// The number.
    #[must_use]
    pub fn get(self) -> f64 {
        f64::from(self.0) / 1000.0
    }

    /// Whether it is a whole number.
    #[must_use]
    pub fn is_whole(self) -> bool {
        self.0.is_multiple_of(1000)
    }

    /// The nearest whole number, halves up.
    #[must_use]
    pub fn nearest(self) -> u8 {
        // At most 5.
        ((self.0 + 500) / 1000) as u8
    }

    /// The score as the formula reads it: from -1 to 1, with 0 in the middle.
    #[must_use]
    pub fn centred(self) -> f64 {
        (f64::from(self.0) - 3000.0) / 2000.0
    }
}

impl Serialize for Score {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.is_whole() {
            serializer.serialize_u8(self.nearest())
        } else {
            serializer.serialize_f64(self.get())
        }
    }
}

impl TryFrom<f64> for Score {
    type Error = NoScore;

    /// Rounds to thousandths. What is out of range then is no score.
    fn try_from(given: f64) -> Result<Self, NoScore> {
        let thousandths = (given * 1000.0).round();
        if (1000.0..=5000.0).contains(&thousandths) {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a whole number from 1000 to 5000"
            )]
            Ok(Self(thousandths as u16))
        } else {
            Err(NoScore(given))
        }
    }
}

/// A number that is no [`Score`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoScore(pub f64);

impl fmt::Display for NoScore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not a number from 1 to 5", self.0)
    }
}

impl std::error::Error for NoScore {}

/// What a scorer says of one text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scores {
    /// How much is left open.
    pub ambiguity: Score,
    /// How easily a sensible solution is wrong unnoticed.
    pub subtlety: Score,
    /// How surely something would say so if the work were wrong; 5 is strong.
    pub verification: Score,
    /// How many places have to agree.
    pub coupling: Score,
    /// How much work it is. It never moves the difficulty.
    pub size: Score,
}

impl Scores {
    /// The names, in the order a scorer is asked for them.
    pub const NAMES: [&'static str; 5] =
        ["ambiguity", "subtlety", "verification", "coupling", "size"];

    /// The scores, in the order of [`NAMES`](Self::NAMES).
    #[must_use]
    pub fn all(&self) -> [Score; 5] {
        [
            self.ambiguity,
            self.subtlety,
            self.verification,
            self.coupling,
            self.size,
        ]
    }
}

/// What each score adds to the difficulty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    /// Of ambiguity; at least 0.
    pub ambiguity: f64,
    /// Of coupling; at least 0.
    pub coupling: f64,
    /// Of subtlety; at least 0.
    pub subtlety: f64,
    /// Of verification; at most 0.
    pub verification: f64,
}

impl Weights {
    /// The weights as a file holds them, to six decimals.
    #[must_use]
    pub fn rounded(self) -> Self {
        Self {
            ambiguity: round6(self.ambiguity),
            coupling: round6(self.coupling),
            subtlety: round6(self.subtlety),
            verification: round6(self.verification),
        }
    }

    /// The difficulty of an item, to six decimals. Size is no argument, so it
    /// cannot move it.
    #[must_use]
    pub fn difficulty(
        &self,
        ambiguity: Score,
        subtlety: Score,
        verification: Score,
        coupling: Score,
    ) -> f64 {
        round6(
            self.ambiguity * ambiguity.centred()
                + self.subtlety * subtlety.centred()
                + self.verification * verification.centred()
                + self.coupling * coupling.centred(),
        )
    }

    fn monotonic(&self) -> bool {
        let finite = [
            self.ambiguity,
            self.coupling,
            self.subtlety,
            self.verification,
        ]
        .iter()
        .all(|w| w.is_finite());
        finite
            && self.ambiguity >= 0.0
            && self.coupling >= 0.0
            && self.subtlety >= 0.0
            && self.verification <= 0.0
    }
}

/// The share of the fitted items below each cut: 10% are to be `trivial`, 20%
/// `easy`, 35% `moderate` and 35% `hard`.
pub const SHARES: [f64; 3] = [0.10, 0.30, 0.65];

/// Where one level ends and the next begins, lowest first. Two that are equal
/// leave the level between them empty.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f64; 3]", into = "[f64; 3]")]
pub struct Cuts([f64; 3]);

impl Cuts {
    /// The cuts that split `values` by [`SHARES`] as nearly as they can: each
    /// lies halfway between two values that occur. `None` when they are all
    /// equal, so that nothing can be told apart.
    #[must_use]
    pub fn of(values: &[f64]) -> Option<Self> {
        let mut sorted: Vec<f64> = values.iter().map(|v| round6(*v)).collect();
        sorted.sort_by(f64::total_cmp);
        // (items below, the cut) wherever the value changes.
        let changes: Vec<(usize, f64)> = sorted
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] < pair[1])
            // Halfway between two values of six decimals takes seven.
            .map(|(i, pair)| (i + 1, ((pair[0] + pair[1]) * 5e6).round() / 1e7))
            .collect();
        #[allow(
            clippy::cast_precision_loss,
            reason = "a count of items is far below 2^52"
        )]
        let off = |below: usize, share: f64| (below as f64 - share * sorted.len() as f64).abs();
        let mut cuts = [0.0; 3];
        for (cut, share) in cuts.iter_mut().zip(SHARES) {
            // The lower one of two that are equally near.
            *cut = changes
                .iter()
                .min_by(|a, b| off(a.0, share).total_cmp(&off(b.0, share)))?
                .1;
        }
        Some(Self(cuts))
    }

    /// The level of a difficulty.
    #[must_use]
    pub fn level(&self, difficulty: f64) -> Difficulty {
        let [easy, moderate, hard] = self.0;
        if difficulty < easy {
            Difficulty::Trivial
        } else if difficulty < moderate {
            Difficulty::Easy
        } else if difficulty < hard {
            Difficulty::Moderate
        } else {
            Difficulty::Hard
        }
    }
}

impl From<Cuts> for [f64; 3] {
    fn from(cuts: Cuts) -> Self {
        cuts.0
    }
}

impl TryFrom<[f64; 3]> for Cuts {
    type Error = &'static str;

    fn try_from(cuts: [f64; 3]) -> Result<Self, Self::Error> {
        if cuts[0] <= cuts[1] && cuts[1] <= cuts[2] {
            Ok(Self(cuts))
        } else {
            Err("the cuts are not in ascending order")
        }
    }
}

/// What a target's formula was fitted on: counts only.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FitSummary {
    /// The items.
    pub items: usize,
    /// Those with rework.
    pub rework: usize,
    /// The seed of the folds.
    pub seed: u64,
    /// The strength of the regularisation.
    pub strength: f64,
    /// Those without rework.
    pub without_rework: usize,
}

/// The formula of one target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetFormula {
    /// Where its levels begin; `None` when it told no two fitted items apart.
    pub cuts: Option<Cuts>,
    /// What it was fitted on.
    pub fit: FitSummary,
    /// Its weights.
    pub weights: Weights,
}

impl TargetFormula {
    /// The difficulty of an item with `scores`.
    #[must_use]
    pub fn difficulty(&self, scores: &Scores) -> f64 {
        self.weights.difficulty(
            scores.ambiguity,
            scores.subtlety,
            scores.verification,
            scores.coupling,
        )
    }

    /// The level of an item with `scores`. A formula that told nothing apart
    /// calls everything `moderate`.
    #[must_use]
    pub fn level(&self, scores: &Scores) -> Difficulty {
        self.cuts.map_or(Difficulty::Moderate, |cuts| {
            cuts.level(self.difficulty(scores))
        })
    }
}

/// The scorer that coefficients were fitted with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScorerId {
    /// The hash of everything beside the prompt that settles its answers.
    pub definition_sha256: String,
    /// The digest of the model's weights; `None` for one that is not local.
    /// A name can be given to other weights, so it alone does not say which
    /// model is meant.
    pub digest: Option<String>,
    /// The longest input it is given, in characters.
    pub max_input_chars: usize,
    /// The model's name.
    pub model: String,
    /// The context it runs with, in tokens; `None` when that is not ours to
    /// set.
    pub num_ctx: Option<u32>,
    /// The hash of the prompt of each target, without an item in it.
    pub prompt_sha256: BTreeMap<String, String>,
    /// The seed it answers with; `None` when that is not ours to set.
    pub seed: Option<u64>,
}

/// The coefficients file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coefficients {
    /// The effort an item is rated at.
    pub effort: Effort,
    /// The version of the file.
    pub format: u32,
    /// The scorer.
    pub scorer: ScorerId,
    /// The formula of each target that has one, by the target's name.
    pub targets: BTreeMap<String, TargetFormula>,
}

/// Why a text holds no coefficients that can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidCoefficients {
    /// It is not the JSON of a coefficients file.
    Malformed(String),
    /// It is of another version.
    Format(u32),
    /// It rates at another effort than [`RATED_AT`].
    Effort(Effort),
    /// A target's weights have a sign that would make the formula fall where
    /// it must rise.
    NotMonotonic(String),
}

impl fmt::Display for InvalidCoefficients {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(message) => write!(f, "it is no coefficients file: {message}"),
            Self::Format(format) => write!(
                f,
                "it has the format {format}, and this program reads {FORMAT}; fit it again"
            ),
            Self::Effort(effort) => {
                write!(f, "it rates at the effort {effort}, not {RATED_AT}")
            }
            Self::NotMonotonic(target) => write!(
                f,
                "a weight of the {target} target has the wrong sign: only verification may count against the difficulty"
            ),
        }
    }
}

impl std::error::Error for InvalidCoefficients {}

impl Coefficients {
    /// Reads a coefficients file's text.
    ///
    /// # Errors
    ///
    /// [`InvalidCoefficients::Malformed`] when it is not the JSON of one,
    /// [`InvalidCoefficients::Format`] and [`InvalidCoefficients::Effort`] when
    /// it was made for something else, and
    /// [`InvalidCoefficients::NotMonotonic`] when a weight has the wrong sign.
    pub fn parse(text: &str) -> Result<Self, InvalidCoefficients> {
        let read: Self = serde_json::from_str(text)
            .map_err(|e| InvalidCoefficients::Malformed(e.to_string()))?;
        if read.format != FORMAT {
            return Err(InvalidCoefficients::Format(read.format));
        }
        if read.effort != RATED_AT {
            return Err(InvalidCoefficients::Effort(read.effort));
        }
        match read.targets.iter().find(|(_, t)| !t.weights.monotonic()) {
            Some((target, _)) => Err(InvalidCoefficients::NotMonotonic(target.clone())),
            None => Ok(read),
        }
    }

    /// The text of the file. Equal coefficients give the same bytes, with the
    /// keys in alphabetical order.
    ///
    /// # Errors
    ///
    /// [`InvalidCoefficients::Malformed`] when they cannot be written as JSON.
    pub fn render(&self) -> Result<String, InvalidCoefficients> {
        // The fields are declared in the order of their names, because the
        // order must not depend on how serde_json was built.
        serde_json::to_string_pretty(self)
            .map(|json| json + "\n")
            .map_err(|e| InvalidCoefficients::Malformed(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The five scores, in the order of [`Scores::NAMES`].
    pub(crate) fn scores(of: [u8; 5]) -> Scores {
        let [ambiguity, subtlety, verification, coupling, size] =
            of.map(|n| Score::try_from(f64::from(n)).expect("a score"));
        Scores {
            ambiguity,
            subtlety,
            verification,
            coupling,
            size,
        }
    }

    fn formula(weights: Weights, cuts: Option<[f64; 3]>) -> TargetFormula {
        TargetFormula {
            cuts: cuts.map(Cuts),
            fit: FitSummary {
                items: 60,
                rework: 30,
                seed: 1,
                strength: 0.1,
                without_rework: 30,
            },
            weights,
        }
    }

    const WEIGHTS: Weights = Weights {
        ambiguity: 0.5,
        coupling: 0.25,
        subtlety: 1.0,
        verification: -0.75,
    };

    /// The five scores in tenths, in the order of [`Scores::NAMES`].
    pub(crate) fn tenths(of: [u8; 5]) -> Scores {
        let [ambiguity, subtlety, verification, coupling, size] =
            of.map(|n| Score::try_from(f64::from(n) / 10.0).expect("a score"));
        Scores {
            ambiguity,
            subtlety,
            verification,
            coupling,
            size,
        }
    }

    /// Every mix of four scores, in tenths: the whole ones and those halfway.
    fn every_demand() -> impl Iterator<Item = [u8; 4]> {
        (0..6561u32).map(|n| [n, n / 9, n / 81, n / 729].map(|d| (d % 9) as u8 * 5 + 10))
    }

    #[test]
    fn size_never_moves_a_rating() {
        let (planning, implementation) = (
            formula(WEIGHTS, Some([-0.8, -0.2, 0.4])),
            formula(
                Weights {
                    ambiguity: 0.1,
                    ..WEIGHTS
                },
                Some([-0.5, 0.0, 0.1]),
            ),
        );
        let mut seen = std::collections::BTreeSet::new();
        for f in [planning, implementation] {
            for [a, s, v, c] in every_demand() {
                let rated = [10, 17, 20, 25, 30, 40, 44, 50].map(|size| {
                    let scores = tenths([a, s, v, c, size]);
                    (f.level(&scores), f.difficulty(&scores).to_bits())
                });
                assert!(rated.iter().all(|r| *r == rated[0]), "{a} {s} {v} {c}");
                seen.insert(rated[0].0);
            }
        }
        assert_eq!(seen.len(), 4, "every level occurs");
    }

    #[test]
    fn a_rating_rises_with_the_demand_and_falls_with_verification() {
        let f = formula(WEIGHTS, Some([-0.8, -0.2, 0.4]));
        for at in every_demand() {
            let level = |[a, s, v, c]: [u8; 4]| {
                let scores = tenths([a, s, v, c, 30]);
                (f.difficulty(&scores), f.level(&scores))
            };
            for (i, stronger) in [(0, true), (1, true), (2, false), (3, true)] {
                if at[i] == 50 {
                    continue;
                }
                let mut next = at;
                next[i] += 5;
                let (low, high) = if stronger { (at, next) } else { (next, at) };
                assert!(level(low).0 < level(high).0, "{at:?} {i}");
                assert!(level(low).1 <= level(high).1, "{at:?} {i}");
            }
        }
    }

    #[test]
    fn only_numbers_from_1_to_5_are_scores() {
        let read = |n: &str| {
            let json = format!(
                r#"{{"ambiguity":{n},"subtlety":2,"verification":3,"coupling":4,"size":5}}"#
            );
            serde_json::from_str::<Scores>(&json).map_err(|e| e.to_string())
        };
        assert_eq!(read("1"), Ok(scores([1, 2, 3, 4, 5])));
        assert_eq!(read("4.0"), Ok(scores([4, 2, 3, 4, 5])));
        for n in ["0", "6", "0.999", "5.001", "-1", "1e9"] {
            let e = read(n).expect_err(n);
            assert!(e.contains("not a number from 1 to 5"), "{e}");
        }
        for n in ["null", "\"3\"", "[3]"] {
            assert!(read(n).is_err(), "{n}");
        }
        let missing = r#"{"ambiguity":1,"subtlety":2,"verification":3,"coupling":4}"#;
        let e = serde_json::from_str::<Scores>(missing).expect_err("no size");
        assert!(e.to_string().contains("missing field `size`"), "{e}");
    }

    #[test]
    fn a_score_is_kept_in_thousandths_and_a_whole_one_is_written_as_one() {
        let score = |x: f64| Score::try_from(x).expect("a score");
        for (given, written, nearest) in [
            (3.0, "3", 3),
            (2.499_4, "2.499", 2),
            (2.499_6, "2.5", 3),
            (1.663_637_225_951_840_2, "1.664", 2),
            // A mean of whole numbers may miss the ends by a rounding error.
            (5.000_000_000_1, "5", 5),
        ] {
            let json = serde_json::to_string(&score(given)).expect("json");
            assert_eq!(json, written);
            assert_eq!(
                serde_json::from_str::<Score>(&json).ok(),
                Some(score(given))
            );
            assert_eq!(score(given).nearest(), nearest, "{given}");
        }
        assert_eq!(score(1.5).centred(), -0.75);
        assert!(score(4.0).is_whole() && !score(4.001).is_whole());
    }

    /// How many of `values` get each level, lowest first.
    fn levels(values: &[f64]) -> [usize; 4] {
        let cuts = Cuts::of(values).expect("cuts");
        [
            Difficulty::Trivial,
            Difficulty::Easy,
            Difficulty::Moderate,
            Difficulty::Hard,
        ]
        .map(|level| values.iter().filter(|v| cuts.level(**v) == level).count())
    }

    #[test]
    fn the_cuts_split_the_items_by_the_fixed_shares() {
        let hundred: Vec<f64> = (0..100).map(|i| f64::from(i) / 8.0).collect();
        assert_eq!(levels(&hundred), [10, 20, 35, 35]);
        assert_eq!(
            Cuts::of(&hundred).map(<[f64; 3]>::from),
            Some([9.5 / 8.0, 29.5 / 8.0, 64.5 / 8.0]),
            "halfway between two values that occur"
        );
        let mut backwards = hundred.clone();
        backwards.reverse();
        assert_eq!(Cuts::of(&backwards), Cuts::of(&hundred));
        // Two neighbours in the sixth decimal are still told apart.
        let near: Vec<f64> = (0..10).map(|i| 0.123_456 + f64::from(i) * 1e-6).collect();
        assert_eq!(levels(&near), [1, 2, 3, 4]);
    }

    #[test]
    fn a_cut_never_parts_equal_values() {
        // 40 of 100 share the lowest value: the first two cuts fall together
        // above them, and no item is `easy`.
        let tied: Vec<f64> = (0..100)
            .map(|i| if i < 40 { 0.0 } else { f64::from(i) })
            .collect();
        assert_eq!(levels(&tied), [40, 0, 25, 35]);
        // Two values make two levels, the outer ones.
        let two: Vec<f64> = (0..10).map(|i| f64::from(i / 5)).collect();
        assert_eq!(levels(&two), [5, 0, 0, 5]);
    }

    #[test]
    fn a_formula_that_tells_nothing_apart_is_moderate() {
        assert_eq!(Cuts::of(&[0.25; 7]), None);
        assert_eq!(Cuts::of(&[]), None);
        let f = formula(Weights::default(), None);
        for [a, s, v, c] in every_demand() {
            assert_eq!(f.level(&tenths([a, s, v, c, 50])), Difficulty::Moderate);
        }
    }

    fn coefficients() -> Coefficients {
        Coefficients {
            effort: RATED_AT,
            format: FORMAT,
            scorer: ScorerId {
                definition_sha256: "d".to_owned(),
                digest: Some("0123".to_owned()),
                max_input_chars: 45_000,
                model: "a-model:4b".to_owned(),
                num_ctx: Some(16_384),
                prompt_sha256: BTreeMap::from([("planning".to_owned(), "p".to_owned())]),
                seed: Some(1),
            },
            targets: BTreeMap::from([
                (
                    "planning".to_owned(),
                    formula(WEIGHTS, Some([-0.1, 0.0, 0.123_456_5])),
                ),
                (
                    "implementation".to_owned(),
                    formula(Weights::default(), None),
                ),
            ]),
        }
    }

    #[test]
    fn a_coefficients_file_reads_back_as_it_was_written() {
        let text = coefficients().render().expect("text");
        assert_eq!(Coefficients::parse(&text), Ok(coefficients()));
        fn sorted(value: &serde_json::Value, text: &str) {
            if let Some(object) = value.as_object() {
                let mut keys: Vec<&String> = object.keys().collect();
                keys.sort();
                let at = |k: &String| text.find(&format!("\"{k}\":")).expect("the key");
                let places: Vec<usize> = keys.into_iter().map(at).collect();
                assert!(places.is_sorted(), "{text}");
                for (k, v) in object {
                    sorted(v, &text[at(k)..]);
                }
            }
        }
        sorted(&serde_json::from_str(&text).expect("json"), &text);
    }

    #[test]
    fn coefficients_that_cannot_be_used_are_refused() {
        let edited = |edit: &dyn Fn(&mut Coefficients)| {
            let mut c = coefficients();
            edit(&mut c);
            Coefficients::parse(&c.render().expect("text")).expect_err("refused")
        };
        assert_eq!(edited(&|c| c.format = 2), InvalidCoefficients::Format(2));
        assert_eq!(
            edited(&|c| c.effort = Effort::High),
            InvalidCoefficients::Effort(Effort::High)
        );
        let e = edited(&|c| {
            let f = c.targets.get_mut("planning").expect("planning");
            f.weights.verification = 0.1;
        });
        assert_eq!(e, InvalidCoefficients::NotMonotonic("planning".to_owned()));
        let e = edited(&|c| {
            let f = c.targets.get_mut("planning").expect("planning");
            f.cuts = Some(Cuts([0.2, 0.1, 0.3]));
        });
        assert!(e.to_string().contains("ascending order"), "{e}");
        assert!(matches!(
            Coefficients::parse("{}"),
            Err(InvalidCoefficients::Malformed(_))
        ));
    }
}
