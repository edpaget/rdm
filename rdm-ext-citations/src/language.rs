//! The interface a programming language is read through.
//!
//! A [`Language`] turns a file's text into its comments and items
//! ([`Parsed`]). Everything after that, from which item a comment covers to
//! what cites a document, works on that result and knows no syntax.

use std::fmt;
use std::ops::Range;
use std::path::Path;

/// One programming language: how its files are recognised and read.
pub trait Language: Send + Sync {
    /// The language's name.
    fn name(&self) -> &str;

    /// The file extensions of its files, without the dot, compared ignoring
    /// ASCII case.
    fn extensions(&self) -> &[String];

    /// What stands between the parts of a qualified name, such as `::`.
    fn separator(&self) -> &str;

    /// The comments and items of the file `text`.
    ///
    /// A file with a syntax error is read as far as it can be, and says where
    /// the first error is ([`Parsed::first_error`]).
    ///
    /// The text is not trusted, so a language bounds the work it does on one
    /// file. The bound is on what it does, not on the time that takes, for the
    /// same file to be read the same way on every machine.
    ///
    /// # Errors
    ///
    /// - [`ParseError::TooComplex`] when reading the file takes more work than
    ///   the language's bound.
    /// - [`ParseError::Unusable`] when the language cannot be read at all,
    ///   whatever the file: its definition is wrong.
    fn parse(&self, text: &str) -> Result<Parsed, ParseError>;
}

/// Why a file was not parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The language's definition cannot be used, for the reason given.
    Unusable(String),
    /// This file takes too much work to read.
    TooComplex,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParseError::Unusable(reason) => reason,
            ParseError::TooComplex => "the file takes too many steps to parse",
        })
    }
}

impl std::error::Error for ParseError {}

/// A file's comments and items.
///
/// Every range is in bytes of the file, starts at the first character of what
/// it covers and ends after the last one that is not white space: a grammar
/// that counts a line break in must take it off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// The comments, in file order, none inside another.
    pub comments: Vec<Comment>,
    /// The items, in file order; one inside another by its range.
    pub items: Vec<RawItem>,
    /// What may stand between a comment and the item it is above, such as
    /// attributes, in file order.
    pub attached: Vec<Range<usize>>,
    /// The first line the parser could not read, when there is one.
    pub first_error: Option<u32>,
}

/// One comment. Consecutive line comments with the same marker, each alone
/// on its line, are one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Where it is.
    pub range: Range<usize>,
    /// What opens it, such as `//`.
    pub marker: String,
    /// Whether it documents the item around it, not the one below.
    pub inner: bool,
    /// Its lines, in order.
    pub lines: Vec<CommentLine>,
}

/// One line of a [`Comment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentLine {
    /// Its line in the file, 1-based.
    pub number: u32,
    /// Its text, without the marker and the white space around it.
    pub text: String,
}

/// One item of a file, such as a function or a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawItem {
    /// Where it is, without the comments and attributes above it.
    pub range: Range<usize>,
    /// What it is, such as `function`.
    pub kind: String,
    /// Its own name, unqualified.
    pub name: String,
}

/// The languages a file can be read in.
#[derive(Default)]
pub struct Languages(Vec<Box<dyn Language>>);

impl Languages {
    /// The languages rdm ships: Rust.
    #[must_use]
    pub fn shipped() -> Languages {
        Languages::default().with(crate::rust::language())
    }

    /// These languages and `language`. An extension two of them claim is the
    /// earlier one's.
    #[must_use]
    pub fn with(mut self, language: impl Language + 'static) -> Languages {
        self.0.push(Box::new(language));
        self
    }

    /// The language of the file at `path`, by its extension.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_citations::language::Languages;
    ///
    /// let languages = Languages::shipped();
    /// assert_eq!(languages.for_path("src/lib.rs").unwrap().name(), "Rust");
    /// assert!(languages.for_path("Makefile").is_none());
    /// ```
    #[must_use]
    pub fn for_path(&self, path: &str) -> Option<&dyn Language> {
        let extension = Path::new(path).extension()?.to_str()?;
        self.0.iter().map(Box::as_ref).find(|language| {
            language
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
    }
}

impl fmt::Debug for Languages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|language| language.name()))
            .finish()
    }
}
