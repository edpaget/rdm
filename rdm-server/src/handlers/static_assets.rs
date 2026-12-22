use axum::http::header;
use axum::response::IntoResponse;

const EDIT_JS: &str = include_str!("../../assets/edit.js");
const REVIEW_HIGHLIGHT_JS: &str = include_str!("../../assets/review-highlight.js");
const REVIEW_ANCHOR_JS: &str = include_str!("../../assets/review-anchor.js");
const FAVICON_SVG: &str = include_str!("../../assets/logo.svg");

/// `GET /static/edit.js` — serves the embedded edit-form client script.
pub async fn edit_js() -> impl IntoResponse {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        EDIT_JS,
    )
}

/// `GET /static/review-highlight.js` — serves the embedded
/// hover-to-highlight client script for review-comment anchors.
pub async fn review_highlight_js() -> impl IntoResponse {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        REVIEW_HIGHLIGHT_JS,
    )
}

/// `GET /static/review-anchor.js` — serves the embedded select-to-anchor
/// client script (selection gesture plus no-reload draft-panel updates).
pub async fn review_anchor_js() -> impl IntoResponse {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        REVIEW_ANCHOR_JS,
    )
}

/// `GET /static/styles.css` — serves the embedded stylesheet.
pub async fn styles_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        rdm_html::STYLES_CSS,
    )
}

/// `GET /favicon.ico` — serves the project logo as an SVG favicon.
///
/// The `.ico` path is the legacy browser convention; the payload is SVG,
/// which modern browsers handle via the `image/svg+xml` content type.
pub async fn favicon() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_SVG,
    )
}
