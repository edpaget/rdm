/// Generic document routes over the kernel's `doc.*` and `edge.*` operations.
pub mod docs;
/// Health check endpoint.
pub mod health;
/// Every registered operation over HTTP: `GET /ops`, `GET` and `POST /ops/{name}`.
pub mod ops;
