//! Check authored Rust links for Kani fixtures through the FSL binding export.

use std::path::Path;

use filament_contract_codegen::OwnedRuleFunctionLink;
#[path = "export_link.rs"]
pub mod export_link;
use export_link::export_from_source;

use super::native_twin::Twin;

/// `relation` may name `BALANCE_VIEW`, `AUDIT_VIEW`, `DEPOSIT_VIEW`, `TRANSFER_VIEW` and
/// `WITHDRAW_VIEW`; each takes the `means` clause of that field or operation parameter in
/// `twin`'s domain. `TRANSFER_RESULT` takes the `result means` clause of `transfer`.
pub fn link_for(
    twin: &Twin,
    clause: &str,
    relation: &str,
    user_crate: &Path,
) -> OwnedRuleFunctionLink {
    let (identity, name, unit, domain) = twin.link_fixture_inputs();
    let (language, body) = std::str::from_utf8(unit)
        .expect("fixture is UTF-8")
        .split_once('\n')
        .expect("fixture language header");
    let (profile, abstraction) = relation
        .trim_start()
        .split_once('\n')
        .expect("linked fixture has a profile and an abstraction");
    let mut abstraction = abstraction.to_owned();
    for (placeholder, field) in [("BALANCE_VIEW", "balance"), ("AUDIT_VIEW", "audit")] {
        if abstraction.contains(placeholder) {
            abstraction = abstraction.replace(placeholder, &twin.integer_field_view(field));
        }
    }
    for (placeholder, operation) in [
        ("DEPOSIT_VIEW", "deposit"),
        ("TRANSFER_VIEW", "transfer"),
        ("WITHDRAW_VIEW", "withdraw"),
    ] {
        if abstraction.contains(placeholder) {
            abstraction =
                abstraction.replace(placeholder, &twin.operation_parameter_view(operation));
        }
    }
    if abstraction.contains("TRANSFER_RESULT") {
        abstraction =
            abstraction.replace("TRANSFER_RESULT", &twin.operation_result_view("transfer"));
    }
    let source = format!("{language}\n{profile}\n{body}\n{abstraction}");
    let link = export_from_source(identity, name, &source, domain, &[clause], user_crate)
        .pop()
        .expect("the requested link is returned");
    assert_eq!(
        link.bound.item,
        twin.clause_site(clause)
            .expect("linked clause is selected")
            .occurrence
    );
    link
}
