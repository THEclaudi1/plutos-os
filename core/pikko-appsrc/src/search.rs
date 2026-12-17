use crate::model::AppEntry;

/// Case-insensitive: name prefix, then name contains, then summary contains,
/// then category. Stable within a tier. A blank query finds nothing.
pub fn search<'a>(entries: &'a [AppEntry], query: &str, limit: usize) -> Vec<&'a AppEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, usize, &AppEntry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let name = e.name.to_lowercase();
            let tier = if name.starts_with(&q) {
                0
            } else if name.contains(&q) {
                1
            } else if e.summary.to_lowercase().contains(&q) {
                2
            } else if e.categories.iter().any(|c| c.to_lowercase().contains(&q)) {
                3
            } else {
                return None;
            };
            Some((tier, i, e))
        })
        .collect();
    hits.sort_by_key(|(t, i, _)| (*t, *i));
    hits.into_iter().take(limit).map(|(_, _, e)| e).collect()
}
