//! Isolated source-backed tests for A8's FSL ProofJob input boundary.

mod generation_context {
    include!("common/generation_context.rs");
}

mod common {
    #[path = "proof_ceilings.rs"]
    pub mod proof_ceilings;
    #[path = "v2_claim.rs"]
    pub mod v2_claim;
}

#[path = "state_frame_support/model.rs"]
mod model;
#[path = "state_frame_support/native_twin.rs"]
mod native_twin;

mod kani_obligations_state_frame {
    pub(crate) mod native_twin {
        pub(crate) use crate::native_twin::*;
    }
}

mod test_invocation {
    include!("common/test_invocation.rs");
}

pub(crate) fn test_invocation_ref() -> fsl_replay::InvocationDocumentRef {
    test_invocation::test_invocation_ref()
}

#[path = "it/v2_clause_obligation_identity.rs"]
mod v2_clause_obligation_identity;
