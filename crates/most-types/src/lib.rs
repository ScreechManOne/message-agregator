//! Shared data model of Most.
//!
//! Plain data only: no logic, no I/O. Every public type derives `serde` (wire format) and
//! `specta::Type` (TypeScript bindings generated into `apps/desktop/ui/src/bindings/`).
//! Changes here are contract changes and go through a separate PR marked `contract:`.

mod account;
mod contact;
mod conversation;
mod ids;
mod matrix;
mod message;
mod search;
mod service;

pub use account::*;
pub use contact::*;
pub use conversation::*;
pub use ids::*;
pub use matrix::*;
pub use message::*;
pub use search::*;
pub use service::*;

/// Registers every public type of this crate in a specta [`Types`](specta::Types) collection.
pub fn register_types(types: specta::Types) -> specta::Types {
    types
        .register::<ConversationId>()
        .register::<MessageId>()
        .register::<AccountId>()
        .register::<ContactId>()
        .register::<UserId>()
        .register::<MediaId>()
        .register::<FolderId>()
        .register::<TimestampMs>()
        .register::<ServiceKind>()
        .register::<ConnectionState>()
        .register::<ConnectedAccount>()
        .register::<ConversationKind>()
        .register::<Conversation>()
        .register::<ConversationFilter>()
        .register::<DeliveryStatus>()
        .register::<Participant>()
        .register::<NoticeKind>()
        .register::<Attachment>()
        .register::<VideoKind>()
        .register::<EmailAddress>()
        .register::<MessageBody>()
        .register::<Reaction>()
        .register::<Message>()
        .register::<OutgoingBody>()
        .register::<AttachmentUpload>()
        .register::<OutgoingMessage>()
        .register::<TimelinePage>()
        .register::<Identity>()
        .register::<Contact>()
        .register::<MergeSuggestion>()
        .register::<SearchQuery>()
        .register::<SearchHit>()
        .register::<RuleCondition>()
        .register::<FolderRule>()
        .register::<Folder>()
        .register::<ExportFormat>()
        .register::<ExportResult>()
}
