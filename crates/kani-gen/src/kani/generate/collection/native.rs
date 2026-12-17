// SPDX-License-Identifier: AGPL-3.0-or-later
//! The machine collection definitions available to the agreement proof generator.

/// Render the flat machine collection definitions for IR-1696 agreement proofs.
///
/// The returned fragment defines the array and length carrier and the operations
/// a proof can call. It carries no proof of agreement and does not enable native
/// rendering of user operations.
pub fn render_native_collection_agreement_operations() -> &'static str {
    include_str!("native/operations.rs")
}
