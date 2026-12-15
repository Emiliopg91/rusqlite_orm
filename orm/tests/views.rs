#![cfg(feature = "derive")]

use rusqlite_orm::{
    dao::{Repository, ViewRepository},
    database::{DatabasePool, DdlVersion, builder::DatabaseConnectionBuilder},
    types::{order_by::OrderBy, where_clause::Where},
};

mod author {
    use rusqlite_orm::Entity;

    use super::stats::AuthorStats;

    #[derive(Entity, Debug, Clone, Default)]
    #[entity(table = "authors")]
    #[primary_key(id)]
    pub struct Author {
        #[autoincrement]
        pub id: i64,
        pub name: String,

        // An entity related to a view
        #[relationship((id, super::stats::view::columns::AUTHOR_ID))]
        pub stats: Option<AuthorStats>,
    }
}

mod book {
    use rusqlite_orm::Entity;

    #[derive(Entity, Debug, Clone, Default)]
    #[entity(table = "books")]
    #[primary_key(id)]
    pub struct Book {
        pub id: i64,
        pub author_id: i64,
        pub title: String,
    }
}

mod stats {
    use rusqlite_orm::View;

    use super::book::Book;

    #[derive(View, Debug, Clone, Default)]
    #[view(name = "author_stats")]
    #[unique("author", (author_id))]
    #[index("books", (books))]
    pub struct AuthorStats {
        pub author_id: i64,
        #[column("author_name")]
        pub name: String,
        pub books: i64,

        #[transient]
        pub note: String,

        // A view related to an entity
        #[relationship((author_id, super::book::entity::columns::AUTHOR_ID))]
        pub book_list: Vec<Book>,
    }
}

mod titles {
    use rusqlite_orm::View;

    /// The schema given explicitly
    #[derive(View, Debug, Clone, Default)]
    #[view(schema = "main", name = "book_titles")]
    pub struct BookTitle {
        pub title: String,
    }
}

use author::{Author, AuthorRepository};
use book::{Book, BookRepository};
use stats::{AuthorStatsRepository, view as stats_view};
use titles::BookTitleRepository;

const DDLS: [DdlVersion; 1] = [DdlVersion {
    version: 1,
    description: "authors, books and their stats",
    sql: "CREATE TABLE authors (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL);
          CREATE TABLE books (id INTEGER PRIMARY KEY, author_id INTEGER NOT NULL, title TEXT NOT NULL);
          CREATE VIEW author_stats AS
              SELECT a.id AS author_id, a.name AS author_name, COUNT(b.id) AS books
              FROM authors a LEFT JOIN books b ON b.author_id = a.id
              GROUP BY a.id;
          CREATE VIEW book_titles AS SELECT title FROM books;",
    update_fn: None,
}];

async fn seeded_db() -> DatabasePool {
    let db = DatabaseConnectionBuilder::default().build("test").unwrap();
    db.create_schema(&DDLS).await.unwrap();

    for name in ["Ann", "Bob"] {
        let mut author = Author {
            name: name.into(),
            ..Default::default()
        };
        AuthorRepository::insert()
            .item(&mut author)
            .execute(&db)
            .await
            .unwrap();
    }
    for (id, title) in [(1, "First"), (2, "Second")] {
        let mut book = Book {
            id,
            author_id: 1,
            title: title.into(),
        };
        BookRepository::insert()
            .item(&mut book)
            .execute(&db)
            .await
            .unwrap();
    }

    db
}

#[test]
fn views_are_selected_and_looked_up_by_their_indexes() {
    pollster::block_on(async {
        let db = seeded_db().await;

        let all = AuthorStatsRepository::select()
            .order_by(OrderBy::Asc(stats_view::columns::AUTHOR_ID))
            .fetch(&db)
            .await
            .unwrap();
        let rows: Vec<_> = all
            .iter()
            .map(|s| (s.author_id, s.name.as_str(), s.books, s.note.as_str()))
            .collect();
        assert_eq!(rows, [(1, "Ann", 2, ""), (2, "Bob", 0, "")]);

        let bob = AuthorStatsRepository::select_by_author(&db, 2)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bob.name, "Bob");
        assert!(
            AuthorStatsRepository::exists_by_author(&db, 1)
                .await
                .unwrap()
        );
        assert!(
            !AuthorStatsRepository::exists_by_author(&db, 3)
                .await
                .unwrap()
        );

        let none = AuthorStatsRepository::select_by_books(&db, 0, None)
            .await
            .unwrap();
        assert_eq!(none.len(), 1);
        assert_eq!(
            AuthorStatsRepository::count_by_books(&db, 2).await.unwrap(),
            1
        );

        let filtered = AuthorStatsRepository::select()
            .where_(Where::Gt(stats_view::columns::BOOKS, 1.into()))
            .count(&db)
            .await
            .unwrap();
        assert_eq!(filtered, 1);

        let titles = BookTitleRepository::select().fetch(&db).await.unwrap();
        let titles: Vec<_> = titles.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["First", "Second"]);
    });
}

#[test]
fn relationships_go_between_views_and_entities() {
    pollster::block_on(async {
        let db = seeded_db().await;

        let mut ann = AuthorStatsRepository::select_by_author(&db, 1)
            .await
            .unwrap()
            .unwrap();
        ann.fetch_book_list_relationship(&db).await.unwrap();
        assert_eq!(ann.book_list.len(), 2);

        let mut bob = AuthorRepository::select_by_id(&db, 2)
            .await
            .unwrap()
            .unwrap();
        bob.fetch_stats_relationship(&db).await.unwrap();
        assert_eq!(bob.stats.unwrap().books, 0);
    });
}
