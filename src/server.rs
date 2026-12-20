use axum::{
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
    routing::{get, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{Arc, Mutex}};

use crate::{Database, Table};

#[derive(Clone)]
struct ApiState {
    db: Arc<Mutex<Database>>,
    token: Arc<String>,
}

#[derive(Deserialize)]
struct PutValue { value: String }

#[derive(Deserialize)]
struct CreateTableBody { name: String, columns: Vec<String> }

#[derive(Deserialize)]
struct QueryBody { statement: String }

#[derive(Serialize)]
struct ValueResponse { key: String, value: String }

#[derive(Serialize)]
struct ErrorResponse { error: String }

type ApiError = (StatusCode, Json<ErrorResponse>);

fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(ErrorResponse { error: message.into() }))
}

fn authorized(headers: &HeaderMap, state: &ApiState) -> bool {
    headers.get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(|value| value == format!("Bearer {}", state.token.as_str()))
        .unwrap_or(false)
}

fn require_auth(headers: &HeaderMap, state: &ApiState) -> Result<(), ApiError> {
    if authorized(headers, state) { Ok(()) } else { Err(error(StatusCode::UNAUTHORIZED, "Missing or invalid bearer token")) }
}

fn lock_db(state: &ApiState) -> Result<std::sync::MutexGuard<'_, Database>, ApiError> {
    state.db.lock().map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Database lock poisoned"))
}

fn db_error(err: crate::DbError) -> ApiError {
    error(StatusCode::BAD_REQUEST, err.to_string())
}

async fn health() -> Json<Value> {
    Json(json!({ "service": "Sandeep Database", "status": "online", "engine": "SDB" }))
}

async fn get_value(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(key): AxumPath<String>,
) -> Result<Json<ValueResponse>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    match db.get(&key) {
        Some(value) => Ok(Json(ValueResponse { key, value: value.to_owned() })),
        None => Err(error(StatusCode::NOT_FOUND, "Key not found")),
    }
}

async fn put_value(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(key): AxumPath<String>,
    Json(body): Json<PutValue>,
) -> Result<StatusCode, ApiError> {
    require_auth(&headers, &state)?;
    lock_db(&state)?.set(key, body.value).map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_value(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(key): AxumPath<String>,
) -> Result<StatusCode, ApiError> {
    require_auth(&headers, &state)?;
    if lock_db(&state)?.delete(key).map_err(db_error)? { Ok(StatusCode::NO_CONTENT) }
    else { Err(error(StatusCode::NOT_FOUND, "Key not found")) }
}

async fn list_values(
    State(state): State<ApiState>, headers: HeaderMap,
) -> Result<Json<Vec<ValueResponse>>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    Ok(Json(db.list().map(|(key, value)| ValueResponse { key: key.into(), value: value.into() }).collect()))
}

async fn list_tables(
    State(state): State<ApiState>, headers: HeaderMap,
) -> Result<Json<Vec<String>>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    Ok(Json(db.table_names().map(str::to_owned).collect()))
}

async fn create_table(
    State(state): State<ApiState>, headers: HeaderMap, Json(body): Json<CreateTableBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_auth(&headers, &state)?;
    lock_db(&state)?.create_table(body.name.clone(), body.columns).map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(json!({ "name": body.name, "created": true }))))
}

async fn get_table(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(name): AxumPath<String>,
) -> Result<Json<Table>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    db.table(&name).cloned().map(Json).ok_or_else(|| error(StatusCode::NOT_FOUND, "Table not found"))
}

async fn list_rows(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(name): AxumPath<String>,
) -> Result<Json<Vec<Value>>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    let table = db.table(&name).ok_or_else(|| error(StatusCode::NOT_FOUND, "Table not found"))?;
    let rows = table.rows.iter().map(|(id, row)| {
        let mut value = row.clone();
        if let Some(object) = value.as_object_mut() { object.insert("_id".into(), Value::from(*id)); }
        value
    }).collect();
    Ok(Json(rows))
}

async fn insert_row(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(name): AxumPath<String>,
    Json(row): Json<Value>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_auth(&headers, &state)?;
    let id = lock_db(&state)?.insert(&name, row).map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "table": name }))))
}

async fn update_row(
    State(state): State<ApiState>, headers: HeaderMap,
    AxumPath((name, id)): AxumPath<(String, u64)>, Json(changes): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    if lock_db(&state)?.update_row(&name, id, changes).map_err(db_error)? {
        Ok(Json(json!({ "updated": true, "id": id })))
    } else { Err(error(StatusCode::NOT_FOUND, "Row not found")) }
}

async fn delete_row(
    State(state): State<ApiState>, headers: HeaderMap,
    AxumPath((name, id)): AxumPath<(String, u64)>,
) -> Result<StatusCode, ApiError> {
    require_auth(&headers, &state)?;
    if lock_db(&state)?.delete_row(&name, id).map_err(db_error)? { Ok(StatusCode::NO_CONTENT) }
    else { Err(error(StatusCode::NOT_FOUND, "Row not found")) }
}

async fn execute_query(
    State(state): State<ApiState>, headers: HeaderMap, Json(body): Json<QueryBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let result = lock_db(&state)?.execute(&body.statement).map_err(db_error)?;
    Ok(Json(json!({ "result": result })))
}

pub async fn serve(path: PathBuf, bind: String) -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("SDB_API_TOKEN")
        .map_err(|_| "SDB_API_TOKEN must be set before starting the API")?;
    if token.len() < 32 {
        return Err("SDB_API_TOKEN must contain at least 32 characters".into());
    }
    let db = Database::open(path)?;
    let state = ApiState { db: Arc::new(Mutex::new(db)), token: Arc::new(token) };
    let app = Router::new()
        .route("/health", get(health))
        .route("/v1/kv", get(list_values))
        .route("/v1/kv/{key}", get(get_value).put(put_value).delete(delete_value))
        .route("/v1/tables", get(list_tables).post(create_table))
        .route("/v1/tables/{name}", get(get_table))
        .route("/v1/tables/{name}/rows", get(list_rows).post(insert_row))
        .route("/v1/tables/{name}/rows/{id}", put(update_row).delete(delete_row))
        .route("/v1/query", axum::routing::post(execute_query))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!("Sandeep Database API listening on {bind}");
    axum::serve(listener, app).await?;
    Ok(())
}
