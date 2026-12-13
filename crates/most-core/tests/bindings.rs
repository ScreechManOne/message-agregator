//! Keeps the generated TypeScript bindings in sync with the Rust contract.
//!
//! Fails when `apps/desktop/ui/src/bindings/types.ts` is stale. Regenerate with
//! `UPDATE_BINDINGS=1 cargo test -p most-core --test bindings`.

use std::path::PathBuf;

fn bindings_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/ui/src/bindings/types.ts")
}

#[test]
fn generated_bindings_are_up_to_date() {
    let expected = most_core::bindings::typescript();
    let path = bindings_path();
    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &expected).unwrap();
        return;
    }
    let actual = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        actual == expected,
        "TypeScript bindings are stale. Run: UPDATE_BINDINGS=1 cargo test -p most-core --test bindings"
    );
}

#[test]
fn bindings_cover_the_contract() {
    let ts = most_core::bindings::typescript();
    for name in [
        "ConversationId",
        "Conversation",
        "Message",
        "MessageBody",
        "OutgoingMessage",
        "ConnectedAccount",
        "ConnectionState",
        "LoginStep",
        "Capabilities",
        "Event",
        "EventKind",
        "CoreEvent",
        "CoreError",
        "SearchQuery",
        "FolderRule",
        "ServiceKind",
    ] {
        assert!(
            ts.contains(&format!("export type {name} ")),
            "missing {name}"
        );
    }
}
