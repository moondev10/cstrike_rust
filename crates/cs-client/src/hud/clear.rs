//! The original's text kept clear of what the engine draws in place of the original's elements
//! ([`HudEngine::text_boxes`](super::HudEngine::text_boxes), elements always in place: nothing
//! that comes and goes, like a kill feed, for the text not to jump with it): a block that
//! crosses one moves to the nearest free place beside it, clear of the other blocks too, and
//! stays there while it lasts (not in the original, whose text has nothing of the engine's to
//! cross).

/// The room left between a moved block and what it keeps clear of, pixels.
const GAP: i32 = 4;

fn crosses(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// Where `block` (`x y w h`) goes clear of `obstacles` on a `screen` (`w h`): where it is when it
/// crosses none; else the free place nearest to it with each side where it was or [`GAP`] off an
/// obstacle's side, on the screen; where it is when there is no such place.
pub(super) fn clear_of(block: [i32; 4], obstacles: &[[i32; 4]], (sw, sh): (i32, i32)) -> [i32; 2] {
    let [x, y, w, h] = block;
    if !obstacles.iter().any(|&o| crosses(block, o)) {
        return [x, y];
    }
    let free = |cx: i32, cy: i32| cx >= 0 && cy >= 0 && cx + w <= sw && cy + h <= sh && !obstacles.iter().any(|&o| crosses([cx, cy, w, h], o));
    let xs: Vec<i32> = std::iter::once(x).chain(obstacles.iter().flat_map(|o| [o[0] - GAP - w, o[0] + o[2] + GAP])).collect();
    let ys: Vec<i32> = std::iter::once(y).chain(obstacles.iter().flat_map(|o| [o[1] - GAP - h, o[1] + o[3] + GAP])).collect();
    xs.iter()
        .flat_map(|&cx| ys.iter().map(move |&cy| (cx, cy)))
        .filter(|&(cx, cy)| free(cx, cy))
        .min_by_key(|&(cx, cy)| {
            let (dx, dy) = (i64::from(cx - x), i64::from(cy - y));
            dx * dx + dy * dy
        })
        .map_or([x, y], |(cx, cy)| [cx, cy])
}

/// Where a block was laid out: the block (`x y w h`) as the server placed it, and how far it
/// moved.
pub(super) type Placed = ([i32; 4], [i32; 2]);

/// How far each of `blocks` (`x y w h`, in drawing order) moves: none for one that crosses none
/// of `boxes`, where the server put it; one laid out before (`kept`, by block) as it moved then,
/// while it is the same block and its place still crosses no box; the others, in order, clear
/// of the boxes and of every block laid out before them ([`clear_of`]), so that two moved off the
/// same box do not land on each other and none jumps when another comes or goes. Copies of a
/// block (a message the server sent again while the first still shows, in the same place) move
/// as the first, on top of it as in the original.
pub(super) fn lay_out(blocks: &[[i32; 4]], kept: &[Option<Placed>], boxes: &[[i32; 4]], screen: (i32, i32)) -> Vec<[i32; 2]> {
    let mut moves = vec![[0, 0]; blocks.len()];
    if boxes.is_empty() {
        return moves;
    }
    let crossing = |b: [i32; 4]| boxes.iter().any(|&o| crosses(b, o));
    let mut taken: Vec<[i32; 4]> = boxes.to_vec();
    taken.extend(blocks.iter().copied().filter(|&b| !crossing(b)));
    // The crossing blocks laid out so far, each once.
    let mut laid: Vec<Placed> = Vec::new();
    let mut fresh = Vec::new();
    for (k, &b) in blocks.iter().enumerate() {
        if !crossing(b) {
            continue;
        }
        let at = |m: [i32; 2]| [b[0] + m[0], b[1] + m[1], b[2], b[3]];
        if let Some(&(_, m)) = laid.iter().find(|(first, _)| *first == b) {
            moves[k] = m;
            continue;
        }
        match kept.get(k).copied().flatten() {
            Some((was, m)) if was == b && !crossing(at(m)) => {
                moves[k] = m;
                taken.push(at(m));
                laid.push((b, m));
            }
            _ => fresh.push(k),
        }
    }
    for k in fresh {
        let b = blocks[k];
        if let Some(&(_, m)) = laid.iter().find(|(first, _)| *first == b) {
            moves[k] = m;
            continue;
        }
        let [x, y] = clear_of(b, &taken, screen);
        moves[k] = [x - b[0], y - b[1]];
        taken.push([x, y, b[2], b[3]]);
        laid.push((b, moves[k]));
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (1920, 1080);

    #[test]
    fn a_block_moves_to_the_nearest_side_of_what_it_crosses() {
        // A radar at the top left: lines across its lower part go just under it.
        let radar = [0, 0, 300, 300];
        assert_eq!(clear_of([20, 220, 200, 100], &[radar], SCREEN), [20, 304]);
        // A bar at the bottom: lines over its top go just above it.
        let bar = [600, 1000, 700, 80];
        assert_eq!(clear_of([700, 980, 300, 40], &[bar], SCREEN), [700, 956]);
        // A narrow box crossed at its side: the block steps aside rather than far down.
        assert_eq!(clear_of([280, 100, 200, 40], &[[0, 0, 300, 600]], SCREEN), [304, 100]);
        // Untouched where it crosses nothing.
        assert_eq!(clear_of([400, 220, 200, 100], &[radar, bar], SCREEN), [400, 220]);
    }

    #[test]
    fn blocks_moved_off_one_box_stack_instead_of_landing_on_each_other() {
        let radar = [0, 0, 300, 300];
        let blocks = [[20, 200, 200, 40], [20, 250, 200, 40], [600, 500, 200, 40]];
        let moves = lay_out(&blocks, &[None, None, None], &[radar], SCREEN);
        assert_eq!(moves[2], [0, 0], "crossing nothing, it stays where the server put it");
        let placed: Vec<[i32; 4]> = blocks.iter().zip(&moves).map(|(b, m)| [b[0] + m[0], b[1] + m[1], b[2], b[3]]).collect();
        assert!(!crosses(placed[0], radar) && !crosses(placed[1], radar));
        assert!(!crosses(placed[0], placed[1]), "{placed:?}");
        assert_eq!(placed[0], [20, 304, 200, 40], "the first just under the radar");
    }

    #[test]
    fn a_moved_block_keeps_off_one_left_in_place() {
        // The second block crosses nothing and stays; the first, moved off the radar, goes
        // round it.
        let radar = [0, 0, 300, 300];
        let blocks = [[20, 260, 200, 40], [20, 306, 200, 40]];
        let moves = lay_out(&blocks, &[None, None], &[radar], SCREEN);
        assert_eq!(moves[1], [0, 0]);
        let first = [20 + moves[0][0], 260 + moves[0][1], 200, 40];
        assert!(!crosses(first, radar) && !crosses(first, blocks[1]), "{first:?}");
    }

    #[test]
    fn copies_of_a_message_move_together() {
        // A message sent again while the first still shows: both on one place under the radar,
        // not one beside the other.
        let radar = [0, 0, 300, 300];
        let copy = [20, 250, 200, 40];
        let moves = lay_out(&[copy, copy], &[None, None], &[radar], SCREEN);
        assert_eq!(moves, [[0, 54], [0, 54]]);
        // The first laid out before, the copy new: the copy joins it.
        let moves = lay_out(&[copy, copy], &[Some((copy, [0, 54])), None], &[radar], SCREEN);
        assert_eq!(moves, [[0, 54], [0, 54]]);
    }

    #[test]
    fn a_moved_block_stays_put_when_another_goes() {
        // Two blocks moved off the radar stack under it; when the first runs out, the second
        // keeps its place rather than rising into the first's.
        let radar = [0, 0, 300, 300];
        let blocks = [[20, 200, 200, 40], [20, 250, 200, 40]];
        let moves = lay_out(&blocks, &[None, None], &[radar], SCREEN);
        let kept = Some((blocks[1], moves[1]));
        assert_eq!(lay_out(&blocks[1..], &[kept], &[radar], SCREEN), [moves[1]]);
        // A changed block (its text, the screen) is laid out anew.
        let changed = [20, 250, 260, 40];
        assert_eq!(lay_out(&[changed], &[kept], &[radar], SCREEN), [[0, 54]]);
    }
}
