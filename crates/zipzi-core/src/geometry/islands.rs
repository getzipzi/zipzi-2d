use crate::VertexId;
use std::collections::HashMap;

/// Faces in the same island share a path across triangle edges. Both islands and
/// their faces follow source order, including when several faces use the same edge.
pub fn triangle_islands<E>(
    triangles: &[[VertexId; 3]],
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<Vec<Vec<usize>>, E> {
    let mut parents: Vec<_> = (0..triangles.len()).collect();
    fn root(parents: &mut [usize], mut i: usize) -> usize {
        while parents[i] != i {
            parents[i] = parents[parents[i]];
            i = parents[i];
        }
        i
    }

    let mut first_face = HashMap::new();
    for (i, &[a, b, c]) in triangles.iter().enumerate() {
        check()?;
        for (a, b) in [(a, b), (b, c), (c, a)] {
            let other = *first_face.entry((a.min(b), a.max(b))).or_insert(i);
            if other != i {
                let other = root(&mut parents, other);
                let here = root(&mut parents, i);
                parents[here] = other;
            }
        }
    }
    drop(first_face);
    let mut islands: Vec<Vec<usize>> = Vec::new();
    let mut island_for_root = vec![usize::MAX; triangles.len()];
    for i in 0..triangles.len() {
        check()?;
        let index = &mut island_for_root[root(&mut parents, i)];
        if *index == usize::MAX {
            *index = islands.len();
            islands.push(Vec::new());
        }
        islands[*index].push(i);
    }
    Ok(islands)
}
