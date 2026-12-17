//! Check authored Rust links for Kani fixtures through the FSL binding export.

use std::path::Path;

use filament_contract_codegen::OwnedRuleFunctionLink;
#[path = "export_link.rs"]
pub mod export_link;
use export_link::export_from_source;

use super::native_twin::Twin;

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
