/// Code-location annotations endpoint.
pub mod annotations;
/// Generic document routes over the kernel's `doc.*` and `edge.*` operations.
pub mod docs;
/// Health check endpoint.
pub mod health;
/// Every registered operation over HTTP: `GET /ops`, `GET` and `POST /ops/{name}`.
pub mod ops;
/// Phase detail endpoint.
pub mod phases;
/// Project listing endpoint.
pub mod projects;
/// Plain-HTML-form endpoints for authoring reviews from detail pages.
pub mod review_forms;
/// Review list, detail, comment, submit, transition, and delete endpoints.
pub mod reviews;
/// Roadmap list and detail endpoints.
pub mod roadmaps;
/// API root endpoint.
pub mod root;
/// Search endpoint.
pub mod search;
/// Embedded static assets (e.g., edit-form client script).
pub mod static_assets;
/// Task list and detail endpoints.
pub mod tasks;
