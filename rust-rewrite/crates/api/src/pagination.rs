use axum::{
    extract::{FromRequestParts, Query},
    http::request::Parts,
};
use serde::{Deserialize, Serialize};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 200;
const DEFAULT_SMALL_LIMIT: i64 = 20;
const MAX_SMALL_LIMIT: i64 = 100;

#[derive(Debug, Deserialize)]
pub struct LimitOffsetParams {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct LimitOffset {
    pub limit: i64,
    pub offset: i64,
}

impl LimitOffset {
    pub fn new(limit: Option<i64>, offset: Option<i64>) -> Self {
        let limit = limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT).max(1);
        let offset = offset.unwrap_or(0).max(0);
        Self { limit, offset }
    }

    pub fn small(limit: Option<i64>, offset: Option<i64>) -> Self {
        let limit = limit
            .unwrap_or(DEFAULT_SMALL_LIMIT)
            .min(MAX_SMALL_LIMIT)
            .max(1);
        let offset = offset.unwrap_or(0).max(0);
        Self { limit, offset }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for LimitOffset {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let params = Query::<LimitOffsetParams>::from_request_parts(parts, state)
            .await
            .map(|q| q.0)
            .unwrap_or(LimitOffsetParams {
                limit: None,
                offset: None,
            });
        Ok(LimitOffset::new(params.limit, params.offset))
    }
}

#[derive(Debug, Serialize)]
pub struct Page<T: Serialize> {
    pub count: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<T>,
}

impl<T: Serialize> Page<T> {
    pub fn new(count: i64, results: Vec<T>, limit: i64, offset: i64, base_url: &str) -> Self {
        let next = if offset + limit < count {
            Some(format!(
                "{}?limit={}&offset={}",
                base_url,
                limit,
                offset + limit
            ))
        } else {
            None
        };
        let previous = if offset > 0 {
            let prev_offset = (offset - limit).max(0);
            Some(format!(
                "{}?limit={}&offset={}",
                base_url, limit, prev_offset
            ))
        } else {
            None
        };
        Self {
            count,
            next,
            previous,
            results,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_limit_and_offset() {
        let lo = LimitOffset::new(None, None);
        assert_eq!(lo.limit, DEFAULT_LIMIT);
        assert_eq!(lo.offset, 0);
    }

    #[test]
    fn limit_clamped_to_max() {
        let lo = LimitOffset::new(Some(9999), None);
        assert_eq!(lo.limit, MAX_LIMIT);
    }

    #[test]
    fn page_next_url_present_when_more_results() {
        let page = Page::new(
            250i64,
            vec![1, 2, 3],
            100,
            0,
            "http://example.com/items/",
        );
        assert!(page.next.is_some());
        assert!(page.previous.is_none());
    }

    #[test]
    fn page_previous_url_present_after_first_page() {
        let page = Page::new(
            250i64,
            vec![1, 2, 3],
            100,
            100,
            "http://example.com/items/",
        );
        assert!(page.previous.is_some());
        assert!(page.next.is_some());
    }

    #[test]
    fn page_no_next_on_last_page() {
        let page = Page::new(
            50i64,
            vec![1, 2],
            100,
            0,
            "http://example.com/items/",
        );
        assert!(page.next.is_none());
    }
}
