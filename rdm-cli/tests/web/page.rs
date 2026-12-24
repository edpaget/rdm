//! Runs a page's own script on the HTML the server sent, under Node, with its
//! requests going to that server. The document it runs in is a stand-in
//! (`page.mjs`), not a browser: layout, focus and native behaviour are not
//! tested with it.

use std::path::Path;

use rdm_devtools::workflow::Host;
use serde_json::{Value, json};

/// A page whose script has run. An element is named by the attribute that
/// marks it, `name` or `name=value`, without the brackets of its selector.
///
/// Its actions wait for the server's answers, so the server must have another
/// thread to answer on.
pub struct Page {
    host: Host,
    page: Value,
}

impl Page {
    /// The page `html` of the server at `origin`, after its script `script`.
    pub fn open(html: &str, script: &str, origin: &str) -> Page {
        let mut host = Host::start_default().unwrap();
        let glue = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/web/page.mjs");
        let module = host.import(&glue).unwrap();
        let args = vec![json!(html), json!(script), json!(origin)];
        let page = host.call_export(&module, "open", args).unwrap();
        Page { host, page }
    }

    fn act(&mut self, member: &str, args: Vec<Value>) -> Value {
        let done = self.host.call(&self.page[member], args);
        done.unwrap_or_else(|err| panic!("{member}: {err}"))
    }

    /// Presses each button in turn, before the server answers any request.
    pub fn click(&mut self, buttons: &[&str]) {
        let buttons = buttons.iter().map(|name| json!(selector(name)));
        self.act("click", buttons.collect());
    }

    /// Submits a form with Enter.
    pub fn submit(&mut self, form: &str) {
        self.act("submit", vec![json!(selector(form))]);
    }

    /// Types `value` in a field.
    pub fn fill(&mut self, field: &str, value: &str) {
        self.act("fill", vec![json!(selector(field)), json!(value)]);
    }

    /// Chooses an option of a select, a radio or a checkbox.
    pub fn choose(&mut self, choice: &str) {
        self.act("choose", vec![json!(selector(choice))]);
    }

    /// What a field holds.
    pub fn value(&mut self, field: &str) -> String {
        self.string("value", field)
    }

    /// The text of an element, its whitespace collapsed.
    pub fn text(&mut self, element: &str) -> String {
        self.string("text", element)
    }

    fn string(&mut self, member: &str, element: &str) -> String {
        let text = self.act(member, vec![json!(selector(element))]);
        text.as_str().unwrap().to_string()
    }

    /// Whether an element is shown.
    pub fn shown(&mut self, element: &str) -> bool {
        self.act("shown", vec![json!(selector(element))]) == json!(true)
    }

    /// Whether a button is disabled.
    pub fn disabled(&mut self, button: &str) -> bool {
        self.act("disabled", vec![json!(selector(button))]) == json!(true)
    }

    /// The requests the script has sent, each with its `method`, `path`,
    /// `headers` and `body`.
    pub fn requests(&mut self) -> Vec<Value> {
        let sent = self.act("requests", Vec::new());
        sent.as_array().unwrap().clone()
    }

    /// How many times the script has reloaded the page.
    pub fn reloads(&mut self) -> u64 {
        self.act("reloads", Vec::new()).as_u64().unwrap()
    }
}

/// The selector of the elements with attribute `name`, or with that value of
/// it.
fn selector(name: &str) -> String {
    format!("[{name}]")
}
