use axum::Router;
use axum::routing::get;

use crate::handlers;
use crate::state::AppState;

/// Header naming the changeset every mutation this server makes belongs to.
///
/// Set on every response from one place, but for those of `/healthz` and the
/// refusals of a request that has no access, so a client that just POSTed a
/// mutation can always name the changeset to reconcile — even under the
/// staging-only default, where the server never commits on its own.
pub const CHANGESET_HEADER: &str = "x-rdm-changeset";

/// Header carrying the "this was staged, not committed" warning and the
/// exact command that lands it.
///
/// Set on **mutating** responses only, and only under the staging-only
/// default: under `--autocommit` the write did reach a commit, so there is
/// nothing pending to report. A resource route's response is mutating when
/// its method is unsafe; an `/ops/{name}` response when the operation
/// `mutates` — a read, or a plan-repo operation that lands or drops what is
/// already staged, stages nothing; the response of a route an extension
/// declares when it wrote something ([`OpMutates`]). Together with
/// the per-mutation stderr warning this is what makes staging loud per
/// *mutation* rather than per *process* — a boot line has long scrolled away
/// by the time a week-old server stages a write.
pub const STAGED_HEADER: &str = "x-rdm-staged";

/// Marks the response of an `/ops/{name}` call by whether its operation
/// mutates, whatever its status, and that of an extension's route by whether
/// it wrote: the header layer decides [`STAGED_HEADER`] from it, not from the
/// method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpMutates(pub bool);

/// The route of one operation: `POST` runs it.
pub(crate) const OPERATION: &str = "/ops/{name}";

/// Whether a request method can have mutated the plan repo.
///
/// The safe methods (RFC 9110 § 9.2.1) never reach a handler that calls
/// [`AppState::post_mutate`], so tagging their responses as "staged" would
/// be noise on every page load.
fn is_mutating(method: &axum::http::Method) -> bool {
    !matches!(
        *method,
        axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
    )
}

/// Builds the application router with all routes and shared state.
///
/// The request-forgery check ([`crate::forgery`]) is the outermost layer,
/// so a forged request is refused before any other layer or handler sees
/// it. Inside it, [`crate::access`] decides what the request may do, and
/// refuses one that may do nothing before it learns even whether its path
/// exists. `/healthz` alone is outside that layer, and says no more than that
/// a server runs.
///
/// A path the server does not route itself is one an extension may have
/// declared: the fallback handler ([`crate::contributed`]) serves it, behind
/// the same layers.
pub fn build_router(state: AppState) -> Router {
    let changeset = state.changeset.clone();
    let staged_notice = state.staged_notice();
    let (guarded, decided) = (state.clone(), state.clone());
    let served = Router::new()
        .route("/projects/{project}/docs", get(handlers::docs::docs_index))
        .route(
            "/projects/{project}/docs/{kind}",
            get(handlers::docs::list_docs),
        )
        .route(
            "/projects/{project}/docs/{kind}/{*id}",
            get(handlers::docs::get_doc),
        )
        .route("/ops", get(handlers::ops::list_operations))
        .route(
            OPERATION,
            get(handlers::ops::describe_operation).post(handlers::ops::call_operation),
        )
        .fallback(crate::contributed::serve)
        .with_state(state)
        // Surfacing the pending changeset happens in exactly one place, so a
        // handler can never forget it.
        .layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let changeset = changeset.clone();
                let staged_notice = staged_notice.clone();
                async move {
                    let unsafe_resource =
                        is_mutating(req.method()) && !req.uri().path().starts_with("/ops/");
                    let mut response = next.run(req).await;
                    let mutating = match response.extensions().get::<OpMutates>() {
                        Some(op) => op.0,
                        None => unsafe_resource,
                    };
                    if let Some(id) = changeset
                        && let Ok(value) = axum::http::HeaderValue::from_str(&id)
                    {
                        response.headers_mut().insert(CHANGESET_HEADER, value);
                    }
                    if mutating
                        && let Some(notice) = staged_notice
                        && let Ok(value) = axum::http::HeaderValue::from_str(&notice)
                    {
                        response.headers_mut().insert(STAGED_HEADER, value);
                    }
                    response
                }
            },
        ))
        .layer(axum::middleware::from_fn_with_state(
            decided,
            crate::access::guard,
        ));
    Router::new()
        .route("/healthz", get(handlers::health::healthz))
        .merge(served)
        .layer(axum::middleware::from_fn_with_state(
            guarded,
            crate::forgery::guard,
        ))
}
