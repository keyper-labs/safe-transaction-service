use crate::errors::AppError;
use crate::models::safe_message::{SafeMessage, SafeMessageConfirmation};

/// Repository for `history_safemessage` and `history_safemessageconfirmation` tables.
pub struct SafeMessageRepo<'a> {
    pub pool: &'a sqlx::PgPool,
}

impl<'a> SafeMessageRepo<'a> {
    /// Returns paginated SafeMessages for a given Safe address.
    /// `ordering` supports: `created`, `modified`, `-created` (default), `-modified`.
    pub async fn find_by_safe(
        &self,
        safe: &[u8],
        limit: i64,
        offset: i64,
        ordering: Option<&str>,
    ) -> Result<Vec<SafeMessage>, AppError> {
        let order_clause = match ordering {
            Some(o) => {
                let desc = o.starts_with('-');
                let col = o.trim_start_matches('-');
                let col = match col {
                    "created" | "modified" => col,
                    _ => "created",
                };
                let dir = if desc { "DESC" } else { "ASC" };
                format!("ORDER BY {col} {dir}")
            }
            None => "ORDER BY created DESC".to_string(),
        };
        let sql = format!(
            r#"
            SELECT *
            FROM history_safemessage
            WHERE safe = $1
            {order_clause}
            LIMIT $2 OFFSET $3
            "#
        );
        let rows = sqlx::query_as::<_, SafeMessage>(&sql)
            .bind(safe)
            .bind(limit)
            .bind(offset)
            .fetch_all(self.pool)
            .await?;

        Ok(rows)
    }

    /// Returns a single SafeMessage by its message_hash.
    pub async fn find_by_hash(
        &self,
        message_hash: &[u8],
    ) -> Result<Option<SafeMessage>, AppError> {
        let row = sqlx::query_as::<_, SafeMessage>(
            r#"
            SELECT *
            FROM history_safemessage
            WHERE message_hash = $1
            "#,
        )
        .bind(message_hash)
        .fetch_optional(self.pool)
        .await?;

        Ok(row)
    }

    /// Creates a new SafeMessage row.
    pub async fn create(
        &self,
        message_hash: &[u8],
        safe: &[u8],
        message: &serde_json::Value,
        proposed_by: &[u8],
        safe_app_id: Option<i32>,
        origin: &serde_json::Value,
    ) -> Result<SafeMessage, AppError> {
        let row = sqlx::query_as::<_, SafeMessage>(
            r#"
            INSERT INTO history_safemessage
                (message_hash, safe, message, proposed_by, safe_app_id, origin, created, modified)
            VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW())
            RETURNING *
            "#,
        )
        .bind(message_hash)
        .bind(safe)
        .bind(message)
        .bind(proposed_by)
        .bind(safe_app_id)
        .bind(origin)
        .fetch_one(self.pool)
        .await?;

        Ok(row)
    }

    /// Adds a confirmation for a SafeMessage.
    /// Uses ON CONFLICT to update the signature if the owner already confirmed.
    pub async fn add_confirmation(
        &self,
        message_hash: &[u8],
        owner: &[u8],
        signature: &[u8],
        signature_type: i16,
    ) -> Result<SafeMessageConfirmation, AppError> {
        let row = sqlx::query_as::<_, SafeMessageConfirmation>(
            r#"
            INSERT INTO history_safemessageconfirmation
                (message_hash, owner, signature, signature_type, created, modified)
            VALUES ($1, $2, $3, $4, NOW(), NOW())
            ON CONFLICT (message_hash, owner) DO UPDATE
                SET signature = EXCLUDED.signature,
                    signature_type = EXCLUDED.signature_type,
                    modified = NOW()
            RETURNING *
            "#,
        )
        .bind(message_hash)
        .bind(owner)
        .bind(signature)
        .bind(signature_type)
        .fetch_one(self.pool)
        .await?;

        // Update the parent SafeMessage's modified timestamp
        sqlx::query(
            r#"
            UPDATE history_safemessage
            SET modified = $2
            WHERE message_hash = $1
            "#,
        )
        .bind(message_hash)
        .bind(row.modified)
        .execute(self.pool)
        .await?;

        Ok(row)
    }

    /// Returns the count of SafeMessages for a given Safe.
    pub async fn count_for_safe(&self, safe: &[u8]) -> Result<i64, AppError> {
        let (count,): (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*)
            FROM history_safemessage
            WHERE safe = $1
            "#,
        )
        .bind(safe)
        .fetch_one(self.pool)
        .await?;

        Ok(count)
    }

    /// Returns all confirmations for a given message_hash, ordered by created ASC.
    pub async fn list_confirmations(
        &self,
        message_hash: &[u8],
    ) -> Result<Vec<SafeMessageConfirmation>, AppError> {
        let rows = sqlx::query_as::<_, SafeMessageConfirmation>(
            r#"
            SELECT *
            FROM history_safemessageconfirmation
            WHERE message_hash = $1
            ORDER BY created ASC
            "#,
        )
        .bind(message_hash)
        .fetch_all(self.pool)
        .await?;

        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_repo_is_importable() {
        let _ = std::marker::PhantomData::<super::SafeMessageRepo<'_>>;
    }
}
