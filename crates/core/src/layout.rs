//! Where the islands go: side by side, the whole row in the middle of the screen.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<K> {
    pub kind: K,
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<K> {
    pub kind: K,
    pub x: f32,
    pub w: f32,
}

/// A row of islands, centred as a whole.
pub fn row<K: Copy>(items: &[Item<K>], width: f32, gap: f32) -> Vec<Placed<K>> {
    let total = items.iter().map(|i| i.w + gap).sum::<f32>() - gap;
    let mut x = ((width - total) / 2.0).round();
    let mut out = Vec::with_capacity(items.len());
    for i in items {
        out.push(Placed { kind: i.kind, x, w: i.w });
        x += i.w + gap;
    }
    out
}

/// How many apps fit. With overflow one slot goes to the "more" button.
pub fn fit_apps(count: usize, slot: f32, pad: f32, room: f32) -> usize {
    fit_apps_rows(count, slot, pad, room, 1)
}

/// How many of `count` fit in `rows` lines of slots. With overflow one slot goes to the "more" button.
pub fn fit_apps_rows(count: usize, slot: f32, pad: f32, room: f32, rows: usize) -> usize {
    let cols = ((room - pad) / slot).floor().max(1.0) as usize;
    let slots = cols.saturating_mul(rows.max(1));
    if count <= slots {
        count
    } else {
        slots.saturating_sub(1)
    }
}

/// Which `n` of them are shown, by how much each matters (0 the most), in the order they have anyway.
pub fn keep(matters: &[u8], n: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..matters.len()).collect();
    v.sort_by_key(|i| matters[*i]);
    v.truncate(n);
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn it(k: char, w: f32) -> Item<char> {
        Item { kind: k, w }
    }
    fn even(p: &[Placed<char>]) -> bool {
        p.windows(2).all(|w| (w[1].x - w[0].x - w[0].w - 8.0).abs() < 1e-3)
    }
    #[test]
    fn the_row_is_centred_whatever_is_in_it() {
        for items in [vec![it('p', 230.0)], vec![it('s', 232.0), it('p', 230.0), it('a', 346.0), it('i', 96.0)], vec![it('p', 200.0), it('a', 300.0)]] {
            let p = row(&items, 1920.0, 8.0);
            let last = p.last().unwrap();
            assert!(even(&p) && p.len() == items.len(), "{p:?}");
            assert!((p[0].x - (1920.0 - last.x - last.w)).abs() <= 1.0, "{p:?}");
        }
    }
    #[test]
    fn closed_apps_give_way_to_open_ones() {
        // Pins 0 to 3, of which 1 is open; then two more that were opened, the last one in use.
        let m = [2, 1, 2, 2, 1, 0];
        assert_eq!(keep(&m, 9), [0, 1, 2, 3, 4, 5]);
        assert_eq!(keep(&m, 4), [0, 1, 4, 5]);
        assert_eq!(keep(&m, 1), [5]);
        assert!(keep(&m, 0).is_empty());
    }
    #[test]
    fn overflow_keeps_room_for_more() {
        assert_eq!(fit_apps(5, 40.0, 10.0, 210.0), 5);
        assert_eq!(fit_apps(6, 40.0, 10.0, 210.0), 4);
        assert_eq!(fit_apps(3, 40.0, 10.0, 0.0), 0);
    }
    #[test]
    fn two_rows_hold_twice_as_many() {
        // Five columns in 210 with a pad of 10.
        assert_eq!(fit_apps_rows(8, 40.0, 10.0, 210.0, 2), 8);
        assert_eq!(fit_apps_rows(11, 40.0, 10.0, 210.0, 2), 9);
        assert_eq!(fit_apps_rows(3, 40.0, 10.0, 0.0, 2), 1);
    }
}
