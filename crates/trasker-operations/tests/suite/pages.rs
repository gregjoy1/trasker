//! The pages that all lists share.

use serde_json::{Value, json};
use trasker_operations::flow::list_lanes;
use trasker_protocol::{ErrorBody, Lane, Page};

use crate::common::{TestWorkspace, read};

fn lanes(workspace: &TestWorkspace, request: &Value) -> Result<Page<Lane>, ErrorBody> {
    list_lanes(
        workspace.context(),
        &workspace.human(),
        read(request).unwrap(),
    )
    .result
    .map_err(|error| error.body())
}

#[test]
fn a_text_that_is_not_a_cursor_is_refused() {
    for after in [json!(""), json!("abc"), json!("W10"), json!("ä"), json!(7)] {
        let refused = read::<trasker_operations::flow::ListLanes>(&json!({"after": after}));

        assert_eq!(
            Vec::from_iter(refused.unwrap_err().fields()),
            ["after"],
            "{after}"
        );
    }
}

#[test]
fn lanes_come_in_the_same_pages() {
    let workspace = TestWorkspace::new();

    for key in ["WEB", "ENG", "OPS"] {
        workspace.add_lane(key);
    }

    let keys = |page: &Page<Lane>| -> Vec<String> {
        page.items.iter().map(|lane| lane.key.clone()).collect()
    };
    let first = lanes(&workspace, &json!({"limit": 2})).unwrap();
    let last = lanes(&workspace, &json!({"limit": 2, "after": first.next_cursor})).unwrap();

    assert_eq!(keys(&first), ["ENG", "OPS"]);
    assert_eq!(keys(&last), ["WEB"]);
    assert_eq!(last.next_cursor, None);
}
