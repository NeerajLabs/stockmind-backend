//! Live PostgreSQL transactional & concurrency integration tests.
//! Run against a live Postgres + pgvector instance (e.g. via docker-compose) with:
//! DATABASE_URL=postgres://postgres:postgres@localhost:5432/stockmind cargo test --test postgres_integration -- --ignored

use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::test]
#[ignore = "Requires live PostgreSQL database via DATABASE_URL"]
async fn concurrent_task_accept_allows_only_one_winner() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await
        .expect("Failed to connect to Postgres");

    let org_id = Uuid::now_v7();
    let wh_id = Uuid::now_v7();
    let task_id = Uuid::now_v7();

    sqlx::query(
        r#"INSERT INTO warehouses (id, organization_id, code, name, width_m, height_m, depth_m) VALUES ($1,$2,$3,'Conc Test',20,8,20)"#,
    )
    .bind(wh_id)
    .bind(org_id)
    .bind(format!("WH-{}", &wh_id.simple().to_string()[..8]))
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        r#"INSERT INTO retrieval_tasks (id, organization_id, warehouse_id, created_by_user_id, status, priority) VALUES ($1,$2,$3,'sup_1','pending','normal')"#,
    )
    .bind(task_id)
    .bind(org_id)
    .bind(wh_id)
    .execute(&pool)
    .await
    .unwrap();

    let p1 = pool.clone();
    let p2 = pool.clone();
    let (r1, r2) = tokio::join!(
        sqlx::query(
            r#"UPDATE retrieval_tasks SET status = 'accepted', assigned_to_user_id = 'w1' WHERE id = $1 AND status = 'pending'"#,
        )
        .bind(task_id)
        .execute(&p1),
        sqlx::query(
            r#"UPDATE retrieval_tasks SET status = 'accepted', assigned_to_user_id = 'w2' WHERE id = $1 AND status = 'pending'"#,
        )
        .bind(task_id)
        .execute(&p2)
    );

    let total_claimed = r1.unwrap().rows_affected() + r2.unwrap().rows_affected();
    assert_eq!(total_claimed, 1, "Only one worker may exclusively claim a retrieval task");

    // Cleanup
    sqlx::query("DELETE FROM warehouses WHERE id = $1").bind(wh_id).execute(&pool).await.unwrap();
}
