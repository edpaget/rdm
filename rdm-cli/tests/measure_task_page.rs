//! `rdm-measure task-page` over the built `rdm`: it asks for the page it says
//! it measures. The times are not looked at.

use std::path::PathBuf;

use rdm_devtools::measure::task_page::{Options, measure};

#[test]
fn the_measured_page_lists_its_backlinks() {
    let options = Options {
        rdm_bin: PathBuf::from(env!("CARGO_BIN_EXE_rdm")),
        tasks: 5,
        backlinks: 3,
        requests: 2,
    };
    let report = measure(&options).unwrap();
    assert_eq!((report.tasks, report.requests), (5, 2));
    assert_eq!(report.backlinks, 3);
    let text = report.render();
    assert!(
        text.starts_with("5 tasks, 3 backlinks, 2 requests\nHTML "),
        "{text}"
    );
}
