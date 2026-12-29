//! `bundle list`: the bundles of the library, each with where it stands, and, for a name that is kept for companions, that it is, which
//! is why a role is never given what such a bundle brings.

use serde_json::json;
use worker_cli::plain;

use super::{faults_of, flags, table_or_json, unreadable, Ctx, Looked};
use crate::companions::is_kept;
use crate::error::{boxed, Failure, NextError};

/// What is said of a bundle whose name is kept for companions and that no companion brings.
pub const KEPT: &str = "the name begins with bin-companion-, which is kept for companions, so a role is given nothing of it";

/// `bundle list`.
pub fn list(ctx: &Ctx<'_>) -> Result<Looked, Failure> {
    rows(ctx, None)
}

/// `bundle show NAME`: the bundle's row, and a fault if the library has none of that name: a bundle of the project hides one of the
/// same name that ctxloom brings, so what is shown is the project's.
pub fn show(ctx: &Ctx<'_>, name: &str) -> Result<Looked, Failure> {
    rows(ctx, Some(name))
}

fn rows(ctx: &Ctx<'_>, only: Option<&str>) -> Result<Looked, Failure> {
    let opened = ctx.open()?;
    let file = opened.app.join("config.yaml").display().to_string();
    let outcome = opened.library.bundle_list(&flags());
    let faults = faults_of(&opened.library, &outcome.notices);
    let list = outcome
        .result
        .map_err(|e| unreadable(&opened.library, &e, &file))?;
    let mut cells = Vec::new();
    let mut json = Vec::new();
    if let Some(name) = only {
        if !list.rows.iter().any(|row| row.name == name) {
            return Err(boxed(NextError::NoSuchItem {
                kind: "bundle".to_owned(),
                ask: plain::line(name),
            }));
        }
    }
    for row in list
        .rows
        .iter()
        .filter(|row| only.is_none_or(|name| row.name == name))
    {
        let why = is_kept(&row.name).then_some(KEPT);
        let source = match (row.origin.is_empty(), row.commit.is_empty()) {
            (_, false) => "pulled",
            (false, _) => "builtin",
            _ => "project",
        };
        cells.push(vec![
            plain::line(&row.name),
            source.to_owned(),
            if row.path.is_empty() {
                "-".to_owned()
            } else {
                plain::line(&row.path)
            },
            why.map_or_else(|| "-".to_owned(), str::to_owned),
        ]);
        json.push(json!({
            "kind": "bundle",
            "name": plain::line(&row.name),
            "bundle": plain::line(&row.reference),
            "reference": plain::line(&row.reference),
            "source": source,
            "file": (!row.path.is_empty()).then(|| plain::line(&row.path)),
            "id": serde_json::Value::Null,
            "tags": row.tags.iter().map(|t| plain::line(t)).collect::<Vec<_>>(),
            "runs": serde_json::Value::Null,
            "state": serde_json::Value::Null,
            "why": why,
        }));
    }
    Ok(Looked {
        out: table_or_json(
            ctx,
            &["NAME", "SOURCE", "FILE", "WHY"],
            &cells,
            json,
            "no bundles",
        )
        .into_bytes(),
        faults,
    })
}
