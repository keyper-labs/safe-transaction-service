use crate::errors::AppError;
use crate::models::token::Token;

/// Repository for `tokens_token` table operations.
pub struct TokenRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

/// Filter/search parameters for token listing.
#[derive(Debug, Default)]
pub struct TokenFilter {
    pub name: Option<String>,
    pub address: Option<Vec<u8>>,
    pub symbol: Option<String>,
    pub decimals: Option<i32>,
    pub decimals_lt: Option<i32>,
    pub decimals_gt: Option<i32>,
    pub search: Option<String>,
    /// Column to order by. Prefix with `-` for DESC. Default: `name`.
    pub ordering: Option<String>,
}

impl<'a> TokenRepo<'a> {
    /// Finds a token by its address (primary key).
    pub async fn find_by_address(
        &self,
        address: &[u8],
    ) -> Result<Option<Token>, AppError> {
        let token = sqlx::query_as::<_, Token>(
            r#"
            SELECT address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
            FROM tokens_token
            WHERE address = $1
            "#,
        )
        .bind(address)
        .fetch_optional(self.pool)
        .await?;

        Ok(token)
    }

    /// Upserts a token — inserts or updates on conflict.
    pub async fn upsert(
        &self,
        address: &[u8],
        name: &str,
        symbol: &str,
        decimals: Option<i32>,
        logo_uri: Option<&str>,
    ) -> Result<Token, AppError> {
        let token = sqlx::query_as::<_, Token>(
            r#"
            INSERT INTO tokens_token (address, name, symbol, decimals, logo_uri)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (address) DO UPDATE SET
                name = EXCLUDED.name,
                symbol = EXCLUDED.symbol,
                decimals = EXCLUDED.decimals,
                logo_uri = EXCLUDED.logo_uri
            RETURNING address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
            "#,
        )
        .bind(address)
        .bind(name)
        .bind(symbol)
        .bind(decimals)
        .bind(logo_uri)
        .fetch_one(self.pool)
        .await?;

        Ok(token)
    }

    /// Returns a filtered, paginated list of tokens.
    pub async fn list_filtered(
        &self,
        limit: i64,
        offset: i64,
        filter: &TokenFilter,
    ) -> Result<Vec<Token>, AppError> {
        let (where_clause, order_clause) = build_clauses_from(filter, 3); // $1=limit, $2=offset
        let sql = format!(
            r#"
            SELECT address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
            FROM tokens_token
            {where_clause}
            {order_clause}
            LIMIT $1 OFFSET $2
            "#
        );

        let mut query = sqlx::query_as::<_, Token>(&sql)
            .bind(limit)
            .bind(offset);
        query = bind_filter_params(query, filter);
        let tokens = query.fetch_all(self.pool).await?;
        Ok(tokens)
    }

    /// Returns a paginated list of tokens (unfiltered, ordered by name).
    pub async fn list(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Token>, AppError> {
        self.list_filtered(limit, offset, &TokenFilter::default()).await
    }

    /// Returns total count of tokens matching the filter.
    pub async fn count_filtered(&self, filter: &TokenFilter) -> Result<i64, AppError> {
        let (where_clause, _) = build_clauses_from(filter, 1); // no limit/offset binds
        let sql = format!(
            "SELECT COUNT(*) FROM tokens_token {where_clause}"
        );

        let mut query = sqlx::query_as::<_, (i64,)>(&sql);
        query = bind_filter_params(query, filter);
        let (count,) = query.fetch_one(self.pool).await?;
        Ok(count)
    }

    /// Returns total count of tokens.
    pub async fn count(&self) -> Result<i64, AppError> {
        self.count_filtered(&TokenFilter::default()).await
    }

    /// Updates token flags dynamically — only SET fields that are Some.
    /// Returns number of rows affected (0 if address not found).
    pub async fn update_flags(
        &self,
        address: &[u8],
        trusted: Option<bool>,
        spam: Option<bool>,
        events_bugged: Option<bool>,
    ) -> Result<u64, AppError> {
        let mut sets = Vec::new();
        let mut idx = 2u32; // $1 = address

        if trusted.is_some() {
            sets.push(format!("trusted = ${idx}"));
            idx += 1;
        }
        if spam.is_some() {
            sets.push(format!("spam = ${idx}"));
            idx += 1;
        }
        if events_bugged.is_some() {
            sets.push(format!("events_bugged = ${idx}"));
            // idx += 1; // last field
        }

        if sets.is_empty() {
            return Ok(0);
        }

        let sql = format!(
            "UPDATE tokens_token SET {} WHERE address = $1",
            sets.join(", ")
        );

        let mut query = sqlx::query(&sql).bind(address);
        if let Some(v) = trusted {
            query = query.bind(v);
        }
        if let Some(v) = spam {
            query = query.bind(v);
        }
        if let Some(v) = events_bugged {
            query = query.bind(v);
        }

        let result = query.execute(self.pool).await?;
        Ok(result.rows_affected())
    }

    /// Finds multiple tokens by their addresses.
    pub async fn find_by_addresses(
        &self,
        addresses: &[Vec<u8>],
    ) -> Result<Vec<Token>, AppError> {
        if addresses.is_empty() {
            return Ok(vec![]);
        }

        let tokens = sqlx::query_as::<_, Token>(
            r#"
            SELECT address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
            FROM tokens_token
            WHERE address = ANY($1::bytea[])
            "#,
        )
        .bind(addresses)
        .fetch_all(self.pool)
        .await?;

        Ok(tokens)
    }
}

/// Allowed ordering columns (mapped from query param to SQL column).
fn parse_ordering(ordering: &str) -> &str {
    match ordering.trim_start_matches('-') {
        "name" => "name",
        "symbol" => "symbol",
        "decimals" => "decimals",
        "address" => "address",
        _ => "name",
    }
}

fn ordering_direction(ordering: &str) -> &str {
    if ordering.starts_with('-') { "DESC" } else { "ASC" }
}

/// Build WHERE clause and ORDER BY clause from filter params.
/// `start_idx` is the first available parameter index (e.g. 3 when $1=limit, $2=offset,
/// or 1 when there are no preceding binds like in count queries).
fn build_clauses_from(filter: &TokenFilter, start_idx: u32) -> (String, String) {
    let mut conditions = Vec::new();
    let mut idx = start_idx;

    // NOTE: bind_filter_params must bind in the exact same order as conditions are pushed here.

    if filter.name.is_some() {
        conditions.push(format!("name = ${idx}"));
        idx += 1;
    }
    if filter.address.is_some() {
        conditions.push(format!("address = ${idx}"));
        idx += 1;
    }
    if filter.symbol.is_some() {
        conditions.push(format!("symbol = ${idx}"));
        idx += 1;
    }
    if filter.decimals.is_some() {
        conditions.push(format!("decimals = ${idx}"));
        idx += 1;
    }
    if filter.decimals_lt.is_some() {
        conditions.push(format!("decimals < ${idx}"));
        idx += 1;
    }
    if filter.decimals_gt.is_some() {
        conditions.push(format!("decimals > ${idx}"));
        idx += 1;
    }
    if filter.search.is_some() {
        // Search by name, symbol, or hex address (encode address to hex for ILIKE match)
        conditions.push(format!(
            "(name ILIKE ${idx} OR symbol ILIKE ${idx} OR encode(address, 'hex') ILIKE ${idx})"
        ));
        // idx += 1; // Only one bind for search (same param reused in all 3 branches)
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    let order_clause = match &filter.ordering {
        Some(o) => {
            let col = parse_ordering(o);
            let dir = ordering_direction(o);
            format!("ORDER BY {col} {dir}")
        }
        None => "ORDER BY name ASC".to_string(),
    };

    (where_clause, order_clause)
}

/// Bind filter parameters in the same order as build_clauses adds conditions.
fn bind_filter_params<'q, T>(
    mut query: sqlx::query::QueryAs<'q, sqlx::Postgres, T, sqlx::postgres::PgArguments>,
    filter: &'q TokenFilter,
) -> sqlx::query::QueryAs<'q, sqlx::Postgres, T, sqlx::postgres::PgArguments> {
    if let Some(ref name) = filter.name {
        query = query.bind(name.as_str());
    }
    if let Some(ref address) = filter.address {
        query = query.bind(address.as_slice());
    }
    if let Some(ref symbol) = filter.symbol {
        query = query.bind(symbol.as_str());
    }
    if let Some(decimals) = filter.decimals {
        query = query.bind(decimals);
    }
    if let Some(decimals_lt) = filter.decimals_lt {
        query = query.bind(decimals_lt);
    }
    if let Some(decimals_gt) = filter.decimals_gt {
        query = query.bind(decimals_gt);
    }
    if let Some(ref search) = filter.search {
        let pattern = format!("%{search}%");
        query = query.bind(pattern);
    }
    query
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<TokenRepo<'_>>;
    }

    #[test]
    fn test_build_clauses_empty_filter() {
        let filter = TokenFilter::default();
        let (w, o) = build_clauses_from(&filter, 3);
        assert_eq!(w, "");
        assert_eq!(o, "ORDER BY name ASC");
    }

    #[test]
    fn test_build_clauses_with_search() {
        let filter = TokenFilter {
            search: Some("USDC".to_string()),
            ..Default::default()
        };
        let (w, o) = build_clauses_from(&filter, 3);
        assert!(w.contains("ILIKE"));
        assert_eq!(o, "ORDER BY name ASC");
    }

    #[test]
    fn test_build_clauses_with_ordering_desc() {
        let filter = TokenFilter {
            ordering: Some("-symbol".to_string()),
            ..Default::default()
        };
        let (_, o) = build_clauses_from(&filter, 3);
        assert_eq!(o, "ORDER BY symbol DESC");
    }

    #[test]
    fn test_parse_ordering_unknown_defaults_to_name() {
        assert_eq!(parse_ordering("unknown_field"), "name");
        assert_eq!(parse_ordering("-unknown"), "name");
    }
}
