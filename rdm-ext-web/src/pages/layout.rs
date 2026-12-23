//! The layout of the project pages around a page of another extension.

use askama::Template;
use rdm_host::ui::{LayoutAnswer, LayoutRequest, layout_answer_schema, layout_request_schema};
use rdm_host::{AdapterHints, ExtensionError, OperationSpec};

use crate::reads::Reads;
use crate::templates::ExtensionPage;
use crate::{KIT, WebExtension};

/// The operation [`lay_out`] answers. No route has it, and it is no command.
pub(crate) fn operation() -> OperationSpec {
    OperationSpec {
        name: WebExtension::LAYOUT.to_string(),
        summary: "Puts an extension's page in the layout of the project pages".to_string(),
        input: layout_request_schema(),
        output: layout_answer_schema(),
        mutates: false,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
}

/// `page` in the layout of every page, its extension's own fragment for the
/// navigation among them.
///
/// # Errors
///
/// The host's, when it could not be asked for the fragments.
pub(crate) fn lay_out(
    reads: &mut Reads<'_>,
    page: LayoutRequest,
) -> Result<LayoutAnswer, ExtensionError> {
    let chrome = reads.chrome(page.project.as_deref())?.at(&page.path);
    let page = ExtensionPage {
        chrome,
        title: page.title,
        extension: page.extension,
        content: page.content,
        project: page.project,
    };
    let html = page
        .render()
        .map_err(|err| KIT.internal("render", err.to_string()))?;
    Ok(LayoutAnswer { html })
}
