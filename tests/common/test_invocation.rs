//! Shared test-only invocation reference.

pub fn test_invocation_ref() -> filament_codegen_replay::replay::InvocationDocumentRef {
    filament_codegen_replay::replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}
