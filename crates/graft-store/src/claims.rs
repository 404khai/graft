//! Scheduler claims and refused writes (ADR 0018).

use graft_core::{ClaimScope, GraftId, Timestamp};
use rusqlite::params;

use crate::{Result, Store};

/// A claim, as stored.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClaimRow {
    /// The graft's name.
    pub graft: String,
    /// The graft's ID.
    pub graft_id: GraftId,
    /// The file, or the directory a [`ClaimScope::Prefix`] claim names.
    pub path: String,
    /// The symbol, or `None` for the whole file.
    pub symbol: Option<String>,
    /// Whether it covers one file or every file under a directory.
    pub scope: ClaimScope,
    /// The plan and position that created it.
    pub plan: Option<(String, u32)>,
}

/// A claim to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewClaim {
    /// The file, or the directory of a [`ClaimScope::Prefix`] claim.
    pub path: String,
    /// The symbol, or `None` for the whole file.
    pub symbol: Option<String>,
    /// Whether it covers one file or every file under a directory.
    pub scope: ClaimScope,
}

impl NewClaim {
    /// A claim on one whole file.
    #[must_use]
    pub fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            symbol: None,
            scope: ClaimScope::File,
        }
    }

    /// A claim on one symbol of a file.
    #[must_use]
    pub fn symbol(path: impl Into<String>, symbol: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            symbol: Some(symbol.into()),
            scope: ClaimScope::File,
        }
    }

    /// A claim on every file under a directory, including files made later.
    #[must_use]
    pub fn prefix(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            symbol: None,
            scope: ClaimScope::Prefix,
        }
    }
}

/// A refused write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionRow {
    /// The graft that wrote.
    pub graft: String,
    /// The file.
    pub path: String,
    /// The verdict, naming the holder.
    pub verdict: String,
    /// When.
    pub at: Timestamp,
}

impl Store {
    /// Records claims for graft `id` (existing ones are kept).
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn add_claims(
        &mut self,
        id: GraftId,
        claims: &[NewClaim],
        plan: Option<(&str, u32)>,
    ) -> Result<()> {
        let gid = id.to_string();
        let path = self.path.clone();
        let sql = |source| crate::StoreError::Sqlite {
            path: path.clone(),
            source,
        };
        let tx = self.conn.transaction().map_err(sql)?;
        for c in claims {
            // A claim already recorded is kept, except that a file claim on
            // a path may be widened to the directory it names: claiming a
            // directory twice must not leave the weaker claim in place.
            tx.execute(
                "INSERT INTO claims (graft_id, path, symbol, scope, plan, plan_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (graft_id, path, symbol) DO UPDATE SET
                     scope = CASE WHEN excluded.scope = 'prefix' THEN 'prefix'
                                  ELSE claims.scope END",
                params![
                    gid,
                    c.path,
                    c.symbol.as_deref().unwrap_or(""),
                    c.scope.as_str(),
                    plan.map(|(p, _)| p),
                    plan.map(|(_, o)| i64::from(o))
                ],
            )
            .map_err(sql)?;
        }
        tx.commit().map_err(sql)
    }

    /// Claims held by live grafts, optionally only those a write to `path`
    /// could meet: the claim on `path` itself, and any directory claim
    /// covering it.
    ///
    /// # Errors
    ///
    /// SQLite errors and [`crate::StoreError::Corrupt`].
    pub fn live_claims(&self, path: Option<&str>) -> Result<Vec<ClaimRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT g.name, c.graft_id, c.path, c.symbol, c.scope, c.plan, c.plan_order
                 FROM claims c JOIN grafts g ON g.graft_id = c.graft_id
                 WHERE g.state = 'live'
                   AND (?1 IS NULL OR c.path = ?1
                        OR (c.scope = 'prefix'
                            AND substr(?1, 1, length(c.path) + 1) = c.path || '/'))
                 ORDER BY g.name, c.path, c.symbol",
            )
            .map_err(|e| self.sql(e))?;
        let rows = stmt
            .query_map([path], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            })
            .map_err(|e| self.sql(e))?;
        let mut out = Vec::new();
        for row in rows {
            let (graft, gid, path, symbol, scope, plan, order) = row.map_err(|e| self.sql(e))?;
            out.push(ClaimRow {
                graft,
                graft_id: gid
                    .parse()
                    .map_err(|e| self.corrupt(format!("claims.graft_id: {e}")))?,
                path,
                symbol: (!symbol.is_empty()).then_some(symbol),
                scope: scope
                    .parse()
                    .map_err(|e| self.corrupt(format!("claims.scope: {e}")))?,
                plan: plan.zip(order.and_then(|o| u32::try_from(o).ok())),
            });
        }
        Ok(out)
    }

    /// Records a refused write.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn record_admission(&mut self, graft: &str, path: &str, verdict: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO admissions (graft_name, path, verdict, at) VALUES (?1, ?2, ?3, ?4)",
                params![graft, path, verdict, Timestamp::now().as_millis()],
            )
            .map_err(|e| self.sql(e))?;
        Ok(())
    }

    /// The most recent `limit` refused writes, oldest first.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn admissions(&self, limit: u32) -> Result<Vec<AdmissionRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT graft_name, path, verdict, at FROM
                 (SELECT * FROM admissions ORDER BY id DESC LIMIT ?1) ORDER BY id",
            )
            .map_err(|e| self.sql(e))?;
        let rows = stmt
            .query_map([i64::from(limit)], |r| {
                Ok(AdmissionRow {
                    graft: r.get(0)?,
                    path: r.get(1)?,
                    verdict: r.get(2)?,
                    at: Timestamp::from_millis(r.get(3)?),
                })
            })
            .map_err(|e| self.sql(e))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| self.sql(e))
    }
}
