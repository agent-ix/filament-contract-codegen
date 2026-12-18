// SPDX-License-Identifier: AGPL-3.0-or-later
// The generator emits this helper, and the agreement proof checks the same source.
fn enum_rank_out_of_domain() -> ! {
    panic!("the enum rank must be within its admitted domain")
}

fn compare_admitted_enum_ranks(
    operator: ::filament_exact::ComparisonOperator,
    ordered: bool,
    count: u32,
    left: i64,
    right: i64,
) -> bool {
    let carrier = |rank| {
        let index = u32::try_from(rank).unwrap_or_else(|_| enum_rank_out_of_domain());
        ::filament_exact::NativeEnum::from_index(0, ordered, index, count)
            .unwrap_or_else(|_| enum_rank_out_of_domain())
    };
    let left = carrier(left);
    let right = carrier(right);
    if left.declaration() != right.declaration()
        || left.member_count() != right.member_count()
        || left.is_ordered() != right.is_ordered()
    {
        panic!("enum operands must have the same admitted declaration");
    }
    if operator.is_ordering() && !left.is_ordered() {
        panic!("ordering requires an admitted ordered enum");
    }
    let left = left.index();
    let right = right.index();
    match operator {
        ::filament_exact::ComparisonOperator::Equal => left == right,
        ::filament_exact::ComparisonOperator::NotEqual => left != right,
        ::filament_exact::ComparisonOperator::Less => left < right,
        ::filament_exact::ComparisonOperator::LessOrEqual => left <= right,
        ::filament_exact::ComparisonOperator::Greater => left > right,
        ::filament_exact::ComparisonOperator::GreaterOrEqual => left >= right,
    }
}
