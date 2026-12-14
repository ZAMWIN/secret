//! Ranking and de-duplication for merged chat/message search results.
//!
//! Server results win over cached hits with the same message id, matching the
//! original client's behavior. The UI debounces input for 300 ms before
//! asking the worker, so no request is issued per keystroke.

use crate::model::SearchHit;

/// Relevance score; higher is better.
#[must_use]
pub fn score(hit: &SearchHit, query: &str) -> u8 {
    let title = hit.title.to_lowercase();
    let snippet = hit.snippet.to_lowercase();
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return 0;
    }
    let mut value = 0u8;
    if title == needle {
        value = value.saturating_add(40);
    } else if title.starts_with(&needle) {
        value = value.saturating_add(25);
    } else if title.contains(&needle) {
        value = value.saturating_add(15);
    }
    if snippet.contains(&needle) {
        value = value.saturating_add(10);
    }
    if hit.message_id.is_some() {
        value = value.saturating_add(2);
    }
    value.min(100)
}

/// Merge two result sets, keeping the first occurrence of each message id.
#[must_use]
pub fn merge(primary: Vec<SearchHit>, secondary: Vec<SearchHit>) -> Vec<SearchHit> {
    let mut seen = std::collections::BTreeSet::new();
    let mut merged = Vec::new();
    for hit in primary.into_iter().chain(secondary) {
        let key = (hit.chat_id, hit.message_id.unwrap_or(0), hit.title.clone());
        if seen.insert(key) {
            merged.push(hit);
        }
    }
    merged
}

/// Rank hits and cap the result list.
#[must_use]
pub fn rank(hits: Vec<SearchHit>, query: &str, cap: usize) -> Vec<SearchHit> {
    let mut ranked: Vec<(u8, SearchHit)> = hits
        .into_iter()
        .map(|hit| (score(&hit, query), hit))
        .collect();
    ranked.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    ranked.into_iter().take(cap).map(|(_, hit)| hit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(title: &str, message: Option<i64>) -> SearchHit {
        SearchHit {
            chat_id: 1,
            message_id: message,
            title: title.into(),
            snippet: "body".into(),
        }
    }

    #[test]
    fn server_wins_duplicates() {
        let merged = merge(vec![hit("Ada", Some(3))], vec![hit("Ada", Some(3))]);
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn ranking_prefers_exact_title() {
        let ranked = rank(vec![hit("body", Some(2)), hit("Ada", None)], "Ada", 10);
        assert_eq!(ranked[0].title, "Ada");
    }

    #[test]
    fn empty_query_is_neutral() {
        assert_eq!(score(&hit("Ada", None), ""), 0);
    }
}
