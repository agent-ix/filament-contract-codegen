// SPDX-License-Identifier: AGPL-3.0-or-later

#[derive(Clone, Copy)]
enum CgKind {
    Sequence,
    OrderedSet,
    Set,
    Bag,
}

#[derive(Clone, Copy)]
struct CgCollection<T, const N: usize> {
    items: [T; N],
    len: usize,
}

impl<T: Copy + Default + Ord, const N: usize> CgCollection<T, N> {
    fn empty() -> Self {
        Self {
            items: [T::default(); N],
            len: 0,
        }
    }

    fn active(&self) -> &[T] {
        &self.items[..self.len]
    }

    // Construction coalesces duplicates and inserts unordered items in canonical order.
    // A produced user field uses read_collection instead, so invalid output is never repaired.
    fn insert(&mut self, item: T, kind: CgKind) -> Option<()> {
        let mut position = self.len;
        match kind {
            CgKind::Sequence => {}
            CgKind::OrderedSet if self.active().contains(&item) => return Some(()),
            CgKind::OrderedSet => {}
            CgKind::Set | CgKind::Bag => {
                for (index, prior) in self.active().iter().enumerate() {
                    if matches!(kind, CgKind::Set) && *prior == item {
                        return Some(());
                    }
                    if *prior > item {
                        position = index;
                        break;
                    }
                }
            }
        }
        if self.len == N {
            return None;
        }
        for index in (position..self.len).rev() {
            self.items[index + 1] = self.items[index];
        }
        self.items[position] = item;
        self.len += 1;
        Some(())
    }
}

fn valid_item<T: Copy + Ord>(
    prefix: &[T],
    index: usize,
    kind: CgKind,
    admits: impl Fn(T) -> bool,
) -> bool {
    let item = prefix[index];
    admits(item)
        && match kind {
            CgKind::Sequence => true,
            CgKind::OrderedSet => !prefix[..index].contains(&item),
            CgKind::Set => index == 0 || prefix[index - 1] < item,
            CgKind::Bag => index == 0 || prefix[index - 1] <= item,
        }
}

fn valid_collection<T: Copy + Ord>(items: &[T], kind: CgKind, admits: impl Fn(T) -> bool) -> bool {
    for index in 0..items.len() {
        if !valid_item(items, index, kind, &admits) {
            return false;
        }
    }
    true
}

fn read_collection<T: Copy + Default + Ord, const N: usize>(
    mut items: impl ExactSizeIterator<Item = T>,
    minimum: usize,
    kind: CgKind,
    admits: impl Fn(T) -> bool,
) -> Option<CgCollection<T, N>> {
    let len = items.len();
    if len < minimum || len > N {
        return None;
    }
    let mut output = CgCollection::empty();
    for index in 0..len {
        output.items[index] = items.next()?;
        if !valid_item(&output.items, index, kind, &admits) {
            return None;
        }
    }
    output.len = len;
    Some(output)
}

fn form_value<T: Copy + Default + Ord, const N: usize>(
    kind: CgKind,
    minimum: usize,
    items: &[T],
) -> Option<CgCollection<T, N>> {
    let mut output = CgCollection::empty();
    for &item in items {
        output.insert(item, kind)?;
    }
    (output.len >= minimum).then_some(output)
}

fn structural_equal<T: Copy + Default + Ord, const N: usize, const M: usize>(
    left: &CgCollection<T, N>,
    right: &CgCollection<T, M>,
) -> bool {
    left.active() == right.active()
}

fn size_value<T, const N: usize>(source: &CgCollection<T, N>) -> i128 {
    source.len as i128
}

fn contains_value<T: Copy + Default + Ord, const N: usize>(
    source: &CgCollection<T, N>,
    probe: T,
) -> bool {
    source.active().contains(&probe)
}

fn index_value<T: Copy + Default + Ord, const N: usize>(
    source: &CgCollection<T, N>,
    index: i128,
) -> Option<T> {
    source.active().get(usize::try_from(index).ok()?).copied()
}

fn first_value<T: Copy + Default + Ord, const N: usize>(source: &CgCollection<T, N>) -> Option<T> {
    source.active().first().copied()
}

fn last_value<T: Copy + Default + Ord, const N: usize>(source: &CgCollection<T, N>) -> Option<T> {
    source.active().last().copied()
}

fn range_value<T: Copy + Default + Ord, const N: usize>(
    kind: CgKind,
    minimum: usize,
    low: i128,
    high: i128,
    mut body: impl FnMut(i128) -> Option<T>,
) -> Option<CgCollection<T, N>> {
    let mut produced = CgCollection::<T, N>::empty();
    if low <= high {
        let len = usize::try_from(high.checked_sub(low)?.checked_add(1)?).ok()?;
        if len > N {
            return None;
        }
        for offset in 0..len {
            produced.items[offset] = body(low + offset as i128)?;
        }
        produced.len = len;
    }
    form_value(kind, minimum, produced.active())
}

fn map_value<T: Copy + Default + Ord, U: Copy + Default + Ord, const N: usize, const M: usize>(
    kind: CgKind,
    minimum: usize,
    source: &CgCollection<T, N>,
    mut body: impl FnMut(T) -> Option<U>,
) -> Option<CgCollection<U, M>> {
    // The evaluator visits all elements in order before forming the result.
    let mut produced = CgCollection::<U, N>::empty();
    for (index, &item) in source.active().iter().enumerate() {
        produced.items[index] = body(item)?;
    }
    produced.len = source.len;
    form_value(kind, minimum, produced.active())
}

fn filter_value<T: Copy + Default + Ord, const N: usize, const M: usize>(
    kind: CgKind,
    minimum: usize,
    source: &CgCollection<T, N>,
    mut predicate: impl FnMut(T) -> Option<bool>,
) -> Option<CgCollection<T, M>> {
    let mut produced = CgCollection::<T, N>::empty();
    for &item in source.active() {
        if predicate(item)? {
            produced.items[produced.len] = item;
            produced.len += 1;
        }
    }
    form_value(kind, minimum, produced.active())
}

fn count_value<T: Copy>(
    source: &[T],
    mut predicate: impl FnMut(T) -> Option<bool>,
) -> Option<i128> {
    let mut count = 0;
    for &item in source {
        if predicate(item)? {
            count += 1;
        }
    }
    Some(count)
}

fn only_value<T: Copy, U>(source: &[T], mut body: impl FnMut(T) -> Option<U>) -> Option<U> {
    let &[item] = source else {
        return None;
    };
    body(item)
}

fn sum_value<T: Copy>(
    source: &[T],
    mut body: impl FnMut(T) -> Option<i128>,
    admits: impl Fn(i128) -> Option<i128>,
) -> Option<i128> {
    let mut total = 0_i128;
    for &item in source {
        total = admits(total.checked_add(body(item)?)?)?;
    }
    admits(total)
}

fn quantify_value<T: Copy>(
    source: &[T],
    universal: bool,
    mut predicate: impl FnMut(T) -> Option<bool>,
) -> Option<bool> {
    for &item in source {
        if predicate(item)? != universal {
            return Some(!universal);
        }
    }
    Some(universal)
}

fn forall_value<T: Copy>(source: &[T], predicate: impl FnMut(T) -> Option<bool>) -> Option<bool> {
    quantify_value(source, true, predicate)
}

fn exists_value<T: Copy>(source: &[T], predicate: impl FnMut(T) -> Option<bool>) -> Option<bool> {
    quantify_value(source, false, predicate)
}

fn convert_value<T: Copy + Default + Ord, const N: usize, const M: usize>(
    kind: CgKind,
    minimum: usize,
    source: &CgCollection<T, N>,
) -> Option<CgCollection<T, M>> {
    form_value(kind, minimum, source.active())
}

fn drop_first_value<T: Copy + Default + Ord, const N: usize, const M: usize>(
    kind: CgKind,
    minimum: usize,
    source: &CgCollection<T, N>,
) -> Option<CgCollection<T, M>> {
    let skip = usize::from(source.len != 0);
    form_value(kind, minimum, &source.active()[skip..])
}

fn remove_value<T: Copy + Default + Ord, const N: usize, const M: usize>(
    kind: CgKind,
    minimum: usize,
    source: &CgCollection<T, N>,
    probe: impl Fn(T) -> bool,
) -> Option<CgCollection<T, M>> {
    let mut removed = false;
    filter_value(kind, minimum, source, |item| {
        if !removed && probe(item) {
            removed = true;
            Some(false)
        } else {
            Some(true)
        }
    })
}

fn fold_value<T: Copy, U>(
    mut source: &[T],
    seed: Option<U>,
    first: impl Fn(T) -> U,
    mut step: impl FnMut(U, T) -> Option<U>,
) -> Option<U> {
    let mut accumulator = match seed {
        Some(seed) => seed,
        None => {
            let (&head, tail) = source.split_first()?;
            source = tail;
            first(head)
        }
    };
    for &item in source {
        accumulator = step(accumulator, item)?;
    }
    Some(accumulator)
}
