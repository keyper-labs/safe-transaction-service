//! Equivalent of Django's `manage.py export_multisig_tx_data`.
//!
//! Exports executed `MultisigTransaction` records (those with a non-null
//! `ethereum_tx_id` and non-empty `origin`) to a pipe-delimited CSV file.

use anyhow::Context;
use sqlx::PgPool;
use tokio::io::AsyncWriteExt;

#[derive(Debug, sqlx::FromRow)]
struct ExportRow {
    execution_date: Option<chrono::DateTime<chrono::Utc>>,
    tx_hash: Vec<u8>,
    safe: Vec<u8>,
    gas_price: i64,
    gas: i64,
    gas_used: i64,
    to_addr: Option<Vec<u8>>,
    failed: Option<bool>,
    origin: serde_json::Value,
}

pub async fn run(pool: &PgPool, file_name: &str) -> anyhow::Result<()> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM history_multisigtransaction \
         WHERE ethereum_tx_id IS NOT NULL AND origin != '{}'::jsonb",
    )
    .fetch_one(pool)
    .await?;

    if count == 0 {
        tracing::info!("no multisig transactions to export");
        return Ok(());
    }

    tracing::info!(count, file = file_name, "exporting multisig tx data");

    let rows: Vec<ExportRow> = sqlx::query_as(
        "SELECT \
            eb.timestamp AS execution_date, \
            mt.ethereum_tx_id AS tx_hash, \
            mt.safe, \
            mt.gas_price::bigint AS gas_price, \
            et.gas::bigint AS gas, \
            et.gas_used::bigint AS gas_used, \
            mt.\"to\" AS to_addr, \
            mt.failed, \
            mt.origin \
         FROM history_multisigtransaction mt \
         JOIN history_ethereumtx et ON et.tx_hash = mt.ethereum_tx_id \
         JOIN history_ethereumblock eb ON eb.number = et.block_id \
         WHERE mt.ethereum_tx_id IS NOT NULL AND mt.origin != '{}'::jsonb \
         ORDER BY eb.timestamp",
    )
    .fetch_all(pool)
    .await
    .context("failed to query multisig transactions")?;

    let mut file = tokio::fs::File::create(file_name)
        .await
        .context("failed to create output file")?;

    // Header
    file.write_all(
        b"Execution date|tx-hash|safe-address|gas_price|gas_limit|gas_used|to|failed|origin\n",
    )
    .await?;

    for row in &rows {
        let date = row
            .execution_date
            .map(|d| d.to_rfc3339())
            .unwrap_or_default();
        let tx_hash = format!("0x{}", hex::encode(&row.tx_hash));
        let safe = format!("0x{}", hex::encode(&row.safe));
        let to = row
            .to_addr
            .as_ref()
            .map(|a| format!("0x{}", hex::encode(a)))
            .unwrap_or_default();
        let failed = row.failed.map(|f| f.to_string()).unwrap_or_default();
        let origin = row.origin.to_string();

        let line = format!(
            "{date}|{tx_hash}|{safe}|{}|{}|{}|{to}|{failed}|{origin}\n",
            row.gas_price, row.gas, row.gas_used,
        );
        file.write_all(line.as_bytes()).await?;
    }

    file.flush().await?;
    tracing::info!(
        count = rows.len(),
        file = file_name,
        "export complete"
    );

    Ok(())
}
