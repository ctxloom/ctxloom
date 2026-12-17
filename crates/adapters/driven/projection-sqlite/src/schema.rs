//! The file's own tables: what it records of the shape it was made for, the
//! stream marks, and one table per declared collection.

use projection_ports::{ColumnKind, Shape};
use sea_query::{Alias, ColumnDef, Index, SqliteQueryBuilder, Table, TableCreateStatement};

pub(crate) const META: &str = "meta";
pub(crate) const MARKS: &str = "marks";

/// The table of a collection.
pub(crate) fn table_of(collection: &str) -> String {
    format!("c_{collection}")
}

/// `meta`: the shape the file was made for.
pub(crate) fn meta() -> TableCreateStatement {
    Table::create()
        .table(Alias::new(META))
        .if_not_exists()
        .col(
            ColumnDef::new(Alias::new("name"))
                .text()
                .not_null()
                .primary_key(),
        )
        .col(ColumnDef::new(Alias::new("value")).text().not_null())
        .to_owned()
}

/// `marks`: where the projector is on each stream.
pub(crate) fn marks() -> TableCreateStatement {
    Table::create()
        .table(Alias::new(MARKS))
        .if_not_exists()
        .col(ColumnDef::new(Alias::new("domain")).text().not_null())
        .col(ColumnDef::new(Alias::new("root")).blob().not_null())
        .col(ColumnDef::new(Alias::new("edition")).text().not_null())
        .col(ColumnDef::new(Alias::new("next")).big_integer().not_null())
        .col(ColumnDef::new(Alias::new("at_secs")).big_integer())
        .col(ColumnDef::new(Alias::new("at_nanos")).integer())
        .primary_key(
            Index::create()
                .col(Alias::new("domain"))
                .col(Alias::new("root"))
                .col(Alias::new("edition")),
        )
        .to_owned()
}

/// Every statement that makes the collections' tables and their indexes.
pub(crate) fn collections(shape: &Shape) -> Vec<String> {
    let mut statements = Vec::new();
    for collection in shape.collections {
        let table = table_of(collection.name);
        let mut create = Table::create();
        create
            .table(Alias::new(&table))
            .col(
                ColumnDef::new(Alias::new("key"))
                    .text()
                    .not_null()
                    .primary_key(),
            )
            .col(ColumnDef::new(Alias::new("body")).blob().not_null());
        for column in collection.index {
            let mut def = ColumnDef::new(Alias::new(column.name));
            match column.kind {
                ColumnKind::Text => def.text(),
                ColumnKind::Integer => def.big_integer(),
            };
            create.col(def.not_null());
        }
        statements.push(create.build(SqliteQueryBuilder));
        for column in collection.index {
            statements.push(
                Index::create()
                    .name(format!("i_{}_{}", collection.name, column.name))
                    .table(Alias::new(&table))
                    .col(Alias::new(column.name))
                    .build(SqliteQueryBuilder),
            );
        }
    }
    statements
}
