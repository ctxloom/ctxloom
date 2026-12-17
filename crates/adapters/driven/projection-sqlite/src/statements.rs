//! Each statement the file runs, built with sea-query and bound for sqlx.

use projection_ports::{
    Cell, Collection, ColumnKind, Doc, Op, ProjectionError, Query, Shape, StreamMark,
};
use sea_query::{Alias, Expr, ExprTrait, Iden, OnConflict, Order, SqliteQueryBuilder, Value};
use sea_query_sqlx::{SqlxBinder, SqlxValues};

use crate::schema::{table_of, MARKS, META};

/// A built statement: its text and its bound values.
pub(crate) type Built = (String, SqlxValues);

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Text(text) => Value::from(text.clone()),
        Cell::Integer(number) => Value::from(*number),
    }
}

fn column(name: &str) -> Alias {
    Alias::new(name)
}

/// The collection of `name` in `shape`, or the refusal.
pub(crate) fn declared<'s>(
    projection: &str,
    shape: &'s Shape,
    name: &str,
) -> Result<&'s Collection, ProjectionError> {
    shape
        .collection(name)
        .ok_or_else(|| ProjectionError::Undeclared {
            projection: projection.to_string(),
            collection: name.to_string(),
            column: String::new(),
        })
}

fn index_column<'c>(
    projection: &str,
    collection: &'c Collection,
    name: &str,
) -> Result<&'c projection_ports::IndexColumn, ProjectionError> {
    collection
        .index
        .iter()
        .find(|column| column.name == name)
        .ok_or_else(|| ProjectionError::Undeclared {
            projection: projection.to_string(),
            collection: collection.name.to_string(),
            column: name.to_string(),
        })
}

/// `doc` as an upsert, after checking its index cells against its collection.
pub(crate) fn put(projection: &str, shape: &Shape, doc: &Doc) -> Result<Built, ProjectionError> {
    let collection = declared(projection, shape, doc.collection)?;
    let fits = doc.index.len() == collection.index.len()
        && doc
            .index
            .iter()
            .zip(collection.index)
            .all(|(cell, column)| cell.kind() == column.kind);
    if !fits {
        return Err(ProjectionError::Malformed {
            projection: projection.to_string(),
            collection: collection.name.to_string(),
            ext_err_txt: format!(
                "{} index cells of the wrong kind or number for {} columns",
                doc.index.len(),
                collection.index.len()
            ),
        });
    }
    let mut columns = vec![column("key"), column("body")];
    let mut values: Vec<sea_query::Expr> = vec![doc.key.clone().into(), doc.body.clone().into()];
    for (cell, def) in doc.index.iter().zip(collection.index) {
        columns.push(column(def.name));
        values.push(value(cell).into());
    }
    let updated: Vec<Alias> = columns.iter().skip(1).cloned().collect();
    Ok(sea_query::Query::insert()
        .into_table(column(&table_of(collection.name)))
        .columns(columns)
        .values_panic(values)
        .on_conflict(
            OnConflict::column(column("key"))
                .update_columns(updated)
                .to_owned(),
        )
        .build_sqlx(SqliteQueryBuilder))
}

/// The statement of one op.
pub(crate) fn op(projection: &str, shape: &Shape, op: &Op) -> Result<Built, ProjectionError> {
    match op {
        Op::Put(doc) => put(projection, shape, doc),
        Op::Delete { collection, key } => {
            let collection = declared(projection, shape, collection)?;
            Ok(sea_query::Query::delete()
                .from_table(column(&table_of(collection.name)))
                .and_where(Expr::col(column("key")).eq(key.clone()))
                .build_sqlx(SqliteQueryBuilder))
        }
        Op::DeleteWhere {
            collection,
            column: name,
            equals,
        } => {
            let collection = declared(projection, shape, collection)?;
            index_column(projection, collection, name)?;
            Ok(sea_query::Query::delete()
                .from_table(column(&table_of(collection.name)))
                .and_where(Expr::col(column(name)).eq(value(equals)))
                .build_sqlx(SqliteQueryBuilder))
        }
        Op::Unmark {
            domain,
            root,
            edition,
        } => Ok(sea_query::Query::delete()
            .from_table(column(MARKS))
            .and_where(Expr::col(column("domain")).eq(domain.clone()))
            .and_where(Expr::col(column("root")).eq(root.clone()))
            .and_where(Expr::col(column("edition")).eq(edition.clone().unwrap_or_default()))
            .build_sqlx(SqliteQueryBuilder)),
    }
}

/// The upsert of a stream's mark.
pub(crate) fn mark(mark: &StreamMark) -> Built {
    let columns = ["domain", "root", "edition", "next", "at_secs", "at_nanos"];
    sea_query::Query::insert()
        .into_table(column(MARKS))
        .columns(columns.map(column))
        .values_panic([
            mark.domain.clone().into(),
            mark.root.clone().into(),
            mark.edition.clone().unwrap_or_default().into(),
            i64::try_from(mark.next).unwrap_or(i64::MAX).into(),
            mark.at.map(|(secs, _)| secs).into(),
            mark.at.map(|(_, nanos)| nanos).into(),
        ])
        .on_conflict(
            OnConflict::columns(["domain", "root", "edition"].map(column))
                .update_columns(["next", "at_secs", "at_nanos"].map(column))
                .to_owned(),
        )
        .build_sqlx(SqliteQueryBuilder)
}

/// Every mark.
pub(crate) fn marks() -> Built {
    sea_query::Query::select()
        .columns(["domain", "root", "edition", "next", "at_secs", "at_nanos"].map(column))
        .from(column(MARKS))
        .build_sqlx(SqliteQueryBuilder)
}

/// The select of `query`'s documents: key, body, then the index columns.
pub(crate) fn select(
    projection: &str,
    shape: &Shape,
    query: &Query,
) -> Result<Built, ProjectionError> {
    let collection = declared(projection, shape, query.collection)?;
    let mut select = sea_query::Query::select();
    select.columns(["key", "body"].map(column));
    select.columns(collection.index.iter().map(|def| column(def.name)));
    select.from(column(&table_of(collection.name)));
    for (name, cell) in &query.equals {
        let def = index_column(projection, collection, name)?;
        if def.kind != cell.kind() {
            return Err(ProjectionError::Malformed {
                projection: projection.to_string(),
                collection: collection.name.to_string(),
                ext_err_txt: format!("the column {name} is compared with a cell of another kind"),
            });
        }
        select.and_where(Expr::col(column(name)).eq(value(cell)));
    }
    if let Some((name, after)) = &query.after {
        let def = index_column(projection, collection, name)?;
        if def.kind != ColumnKind::Integer {
            return Err(ProjectionError::Malformed {
                projection: projection.to_string(),
                collection: collection.name.to_string(),
                ext_err_txt: format!("the column {name} is not an integer"),
            });
        }
        select.and_where(Expr::col(column(name)).gt(*after));
    }
    if let Some(name) = query.order {
        index_column(projection, collection, name)?;
        select.order_by(column(name), Order::Asc);
    }
    select.order_by(column("key"), Order::Asc);
    Ok(select.build_sqlx(SqliteQueryBuilder))
}

/// The identity of the store the rows were folded from, read.
pub(crate) fn identity_read() -> Built {
    sea_query::Query::select()
        .column(column("value"))
        .from(column(META))
        .and_where(Expr::col(column("name")).eq("store"))
        .build_sqlx(SqliteQueryBuilder)
}

/// The identity of the store the rows were folded from, written.
pub(crate) fn identity_write(identity: &str) -> Built {
    sea_query::Query::insert()
        .into_table(column(META))
        .columns(["name", "value"].map(column))
        .values_panic(["store".into(), identity.into()])
        .on_conflict(
            OnConflict::column(column("name"))
                .update_column(column("value"))
                .to_owned(),
        )
        .build_sqlx(SqliteQueryBuilder)
}

/// Every row of `table` deleted.
pub(crate) fn delete_all(table: &str) -> Built {
    sea_query::Query::delete()
        .from_table(column(table))
        .build_sqlx(SqliteQueryBuilder)
}

/// The shape's stamp, read.
pub(crate) fn stamp_read() -> Built {
    sea_query::Query::select()
        .column(column("value"))
        .from(column(META))
        .and_where(Expr::col(column("name")).eq("shape"))
        .build_sqlx(SqliteQueryBuilder)
}

/// The shape's stamp, written.
pub(crate) fn stamp_write(fingerprint: &str) -> Built {
    sea_query::Query::insert()
        .into_table(column(META))
        .columns(["name", "value"].map(column))
        .values_panic(["shape".into(), fingerprint.into()])
        .on_conflict(
            OnConflict::column(column("name"))
                .update_column(column("value"))
                .to_owned(),
        )
        .build_sqlx(SqliteQueryBuilder)
}

/// The names of the file's tables, SQLite's own excluded.
pub(crate) fn tables() -> Built {
    sea_query::Query::select()
        .column(column("name"))
        .from(column("sqlite_master"))
        .and_where(Expr::col(column("type")).eq("table"))
        .and_where(Expr::col(column("name")).not_like("sqlite_%"))
        .build_sqlx(SqliteQueryBuilder)
}

/// `table` dropped, if it is there.
pub(crate) fn drop_table(table: &str) -> String {
    sea_query::Table::drop()
        .table(column(table))
        .if_exists()
        .build(SqliteQueryBuilder)
}

#[allow(dead_code, reason = "Iden is the trait Alias is built through")]
fn _iden_in_scope(_: &dyn Iden) {}
