use axum::{
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}};

use crate::{Database, Table, TransactionOperation};

#[derive(Clone)]
struct ApiState {
    db: Arc<Mutex<Database>>,
    token: Arc<String>,
    tenant_tokens: Arc<HashMap<String, String>>,
    tenant_dbs: Arc<Mutex<HashMap<String, Arc<Mutex<Database>>>>>,
    data_dir: Arc<PathBuf>,
}

#[derive(Deserialize)]
struct PutValue { value: String }

#[derive(Deserialize)]
struct PageParams { limit: Option<usize>, offset: Option<usize>, prefix: Option<String> }

fn page_bounds(params: &PageParams) -> Result<(usize, usize), ApiError> {
    let limit = params.limit.unwrap_or(100);
    let offset = params.offset.unwrap_or(0);
    if limit == 0 || limit > 1000 {
        return Err(error(StatusCode::BAD_REQUEST, "limit must be between 1 and 1000"));
    }
    Ok((limit, offset))
}

#[derive(Deserialize)]
struct CreateTableBody { name: String, columns: Vec<String> }

#[derive(Deserialize)]
struct IndexBody { column: String }

#[derive(Deserialize)]
struct IndexLookupBody { value: Value }

#[derive(Deserialize)]
struct QueryBody { statement: String }

#[derive(Deserialize)]
struct TransactionBody { operations: Vec<TransactionOperation> }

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

async fn database_stats(State(state): State<ApiState>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let stats = lock_db(&state)?.stats().map_err(db_error)?;
    Ok(Json(json!({"key_count":stats.key_count,"table_count":stats.table_count,"row_count":stats.row_count,"storage_bytes":stats.storage_bytes})))
}

async fn tenant_database_stats(State(state): State<ApiState>, headers: HeaderMap, AxumPath(name): AxumPath<String>) -> Result<Json<Value>, ApiError> {
    let db = tenant_db(&state, &name, &headers)?;
    let db = db.lock().map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Database lock poisoned"))?;
    let stats = db.stats().map_err(db_error)?;
    Ok(Json(json!({"database":name,"key_count":stats.key_count,"table_count":stats.table_count,"row_count":stats.row_count,"storage_bytes":stats.storage_bytes})))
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

async fn list_values_page(
    State(state): State<ApiState>, headers: HeaderMap, Query(params): Query<PageParams>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let (limit, offset) = page_bounds(&params)?;
    let prefix = params.prefix.as_deref().unwrap_or("");
    let db = lock_db(&state)?;
    let matching: Vec<_> = db.list().filter(|(key, _)| key.starts_with(prefix)).collect();
    let total = matching.len();
    let values: Vec<ValueResponse> = matching.into_iter().skip(offset).take(limit)
        .map(|(key,value)| ValueResponse { key:key.into(), value:value.into() }).collect();
    Ok(Json(json!({"items":values,"limit":limit,"offset":offset,"total":total,"prefix":prefix})))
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

async fn list_rows_page(
    State(state): State<ApiState>, headers: HeaderMap, AxumPath(name): AxumPath<String>,
    Query(params): Query<PageParams>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let (limit, offset) = page_bounds(&params)?;
    let db = lock_db(&state)?;
    let table = db.table(&name).ok_or_else(|| error(StatusCode::NOT_FOUND, "Table not found"))?;
    let total = table.rows.len();
    let rows: Vec<Value> = table.rows.iter().skip(offset).take(limit).map(|(id, row)| {
        let mut value = row.clone();
        if let Some(object) = value.as_object_mut() { object.insert("_id".into(), Value::from(*id)); }
        value
    }).collect();
    Ok(Json(json!({"rows":rows,"limit":limit,"offset":offset,"total":total})))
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

async fn create_index(State(state): State<ApiState>, headers: HeaderMap, AxumPath(table): AxumPath<String>, Json(body): Json<IndexBody>) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_auth(&headers, &state)?;
    lock_db(&state)?.create_index(&table, &body.column).map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(json!({"table":table,"column":body.column,"created":true}))))
}

async fn lookup_index(State(state): State<ApiState>, headers: HeaderMap, AxumPath((table,column)): AxumPath<(String,String)>, Json(body): Json<IndexLookupBody>) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let db = lock_db(&state)?;
    let ids = db.lookup_index(&table, &column, &body.value).map_err(db_error)?;
    let rows: Vec<Value> = ids.into_iter().filter_map(|id| db.table(&table).and_then(|t| t.rows.get(&id)).map(|row| {
        let mut value=row.clone(); if let Some(object)=value.as_object_mut(){object.insert("_id".into(),Value::from(id));} value
    })).collect();
    Ok(Json(json!({"rows":rows})))
}

async fn execute_query(
    State(state): State<ApiState>, headers: HeaderMap, Json(body): Json<QueryBody>,
) -> Result<Json<Value>, ApiError> {
    require_auth(&headers, &state)?;
    let result = lock_db(&state)?.execute(&body.statement).map_err(db_error)?;
    Ok(Json(json!({ "result": result })))
}

async fn execute_transaction(State(state):State<ApiState>,headers:HeaderMap,Json(body):Json<TransactionBody>)->Result<Json<Value>,ApiError>{
    require_auth(&headers,&state)?;
    let count=body.operations.len();
    lock_db(&state)?.transaction(body.operations).map_err(db_error)?;
    Ok(Json(json!({"committed":true,"operations":count})))
}


fn valid_database_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn tenant_db(state: &ApiState, name: &str, headers: &HeaderMap) -> Result<Arc<Mutex<Database>>, ApiError> {
    if !valid_database_name(name) { return Err(error(StatusCode::BAD_REQUEST, "Invalid database name")); }
    let supplied = headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "Missing or invalid bearer token"))?;
    let expected = state.tenant_tokens.get(name).ok_or_else(|| error(StatusCode::NOT_FOUND, "Database not found"))?;
    if supplied != expected { return Err(error(StatusCode::UNAUTHORIZED, "Missing or invalid bearer token")); }
    let mut databases = state.tenant_dbs.lock().map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "Database registry lock poisoned"))?;
    if let Some(db) = databases.get(name) { return Ok(db.clone()); }
    let db = Arc::new(Mutex::new(Database::open(state.data_dir.join(format!("{name}.sdb"))).map_err(db_error)?));
    databases.insert(name.to_owned(), db.clone());
    Ok(db)
}
async fn tenant_get(State(s): State<ApiState>, h: HeaderMap, AxumPath((n,k)): AxumPath<(String,String)>) -> Result<Json<ValueResponse>,ApiError> {
    let db=tenant_db(&s,&n,&h)?; let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    db.get(&k).map(|v|Json(ValueResponse{key:k,value:v.to_owned()})).ok_or_else(||error(StatusCode::NOT_FOUND,"Key not found"))
}
async fn tenant_put(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,k)):AxumPath<(String,String)>,Json(b):Json<PutValue>)->Result<StatusCode,ApiError>{
    tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.set(k,b.value).map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn tenant_delete(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,k)):AxumPath<(String,String)>)->Result<StatusCode,ApiError>{
    if tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.delete(k).map_err(db_error)? {Ok(StatusCode::NO_CONTENT)}
    else {Err(error(StatusCode::NOT_FOUND,"Key not found"))}
}
async fn tenant_list_page(
    State(s): State<ApiState>, h: HeaderMap, AxumPath(n): AxumPath<String>, Query(params): Query<PageParams>,
) -> Result<Json<Value>,ApiError> {
    let (limit,offset)=page_bounds(&params)?;
    let prefix=params.prefix.as_deref().unwrap_or("");
    let db=tenant_db(&s,&n,&h)?;
    let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    let matching:Vec<_>=db.list().filter(|(key,_)|key.starts_with(prefix)).collect();
    let total=matching.len();
    let items:Vec<ValueResponse>=matching.into_iter().skip(offset).take(limit)
        .map(|(key,value)|ValueResponse{key:key.into(),value:value.into()}).collect();
    Ok(Json(json!({"items":items,"limit":limit,"offset":offset,"total":total,"prefix":prefix})))
}

async fn tenant_list(State(s):State<ApiState>,h:HeaderMap,AxumPath(n):AxumPath<String>)->Result<Json<Vec<ValueResponse>>,ApiError>{
    let db=tenant_db(&s,&n,&h)?;let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    Ok(Json(db.list().map(|(k,v)|ValueResponse{key:k.into(),value:v.into()}).collect()))
}

async fn tenant_tables(State(s):State<ApiState>,h:HeaderMap,AxumPath(n):AxumPath<String>)->Result<Json<Vec<String>>,ApiError>{
    let db=tenant_db(&s,&n,&h)?;let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    Ok(Json(db.table_names().map(str::to_owned).collect()))
}
async fn tenant_create_table(State(s):State<ApiState>,h:HeaderMap,AxumPath(n):AxumPath<String>,Json(b):Json<CreateTableBody>)->Result<(StatusCode,Json<Value>),ApiError>{
    tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.create_table(b.name.clone(),b.columns).map_err(db_error)?;
    Ok((StatusCode::CREATED,Json(json!({"name":b.name,"created":true}))))
}
async fn tenant_get_table(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t)):AxumPath<(String,String)>)->Result<Json<Table>,ApiError>{
    let db=tenant_db(&s,&n,&h)?;let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    db.table(&t).cloned().map(Json).ok_or_else(||error(StatusCode::NOT_FOUND,"Table not found"))
}
async fn tenant_rows(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t)):AxumPath<(String,String)>)->Result<Json<Vec<Value>>,ApiError>{
    let db=tenant_db(&s,&n,&h)?;let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    let table=db.table(&t).ok_or_else(||error(StatusCode::NOT_FOUND,"Table not found"))?;
    Ok(Json(table.rows.iter().map(|(id,row)|{let mut v=row.clone();if let Some(o)=v.as_object_mut(){o.insert("_id".into(),Value::from(*id));}v}).collect()))
}
async fn tenant_rows_page(
    State(s): State<ApiState>, h: HeaderMap, AxumPath((n,t)): AxumPath<(String,String)>,
    Query(params): Query<PageParams>,
) -> Result<Json<Value>,ApiError> {
    let (limit,offset)=page_bounds(&params)?;
    let db=tenant_db(&s,&n,&h)?;
    let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    let table=db.table(&t).ok_or_else(||error(StatusCode::NOT_FOUND,"Table not found"))?;
    let total=table.rows.len();
    let rows:Vec<Value>=table.rows.iter().skip(offset).take(limit).map(|(id,row)|{
        let mut v=row.clone();if let Some(o)=v.as_object_mut(){o.insert("_id".into(),Value::from(*id));}v
    }).collect();
    Ok(Json(json!({"rows":rows,"limit":limit,"offset":offset,"total":total})))
}

async fn tenant_insert_row(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t)):AxumPath<(String,String)>,Json(row):Json<Value>)->Result<(StatusCode,Json<Value>),ApiError>{
    let id=tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.insert(&t,row).map_err(db_error)?;
    Ok((StatusCode::CREATED,Json(json!({"id":id,"table":t}))))
}
async fn tenant_update_row(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t,id)):AxumPath<(String,String,u64)>,Json(changes):Json<Value>)->Result<Json<Value>,ApiError>{
    if tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.update_row(&t,id,changes).map_err(db_error)?{Ok(Json(json!({"updated":true,"id":id})))}else{Err(error(StatusCode::NOT_FOUND,"Row not found"))}
}
async fn tenant_delete_row(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t,id)):AxumPath<(String,String,u64)>)->Result<StatusCode,ApiError>{
    if tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.delete_row(&t,id).map_err(db_error)?{Ok(StatusCode::NO_CONTENT)}else{Err(error(StatusCode::NOT_FOUND,"Row not found"))}
}
async fn tenant_create_index(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t)):AxumPath<(String,String)>,Json(b):Json<IndexBody>)->Result<(StatusCode,Json<Value>),ApiError>{
    tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.create_index(&t,&b.column).map_err(db_error)?;
    Ok((StatusCode::CREATED,Json(json!({"table":t,"column":b.column,"created":true}))))
}
async fn tenant_lookup_index(State(s):State<ApiState>,h:HeaderMap,AxumPath((n,t,c)):AxumPath<(String,String,String)>,Json(b):Json<IndexLookupBody>)->Result<Json<Value>,ApiError>{
    let db=tenant_db(&s,&n,&h)?;let db=db.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?;
    let ids=db.lookup_index(&t,&c,&b.value).map_err(db_error)?;
    let rows:Vec<Value>=ids.into_iter().filter_map(|id|db.table(&t).and_then(|x|x.rows.get(&id)).map(|row|{let mut v=row.clone();if let Some(o)=v.as_object_mut(){o.insert("_id".into(),Value::from(id));}v})).collect();
    Ok(Json(json!({"rows":rows})))
}

async fn tenant_query(State(s):State<ApiState>,h:HeaderMap,AxumPath(n):AxumPath<String>,Json(b):Json<QueryBody>)->Result<Json<Value>,ApiError>{
    let result=tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.execute(&b.statement).map_err(db_error)?;
    Ok(Json(json!({"result":result})))
}

async fn tenant_transaction(State(s):State<ApiState>,h:HeaderMap,AxumPath(n):AxumPath<String>,Json(b):Json<TransactionBody>)->Result<Json<Value>,ApiError>{
    let count=b.operations.len();
    tenant_db(&s,&n,&h)?.lock().map_err(|_|error(StatusCode::INTERNAL_SERVER_ERROR,"Database lock poisoned"))?.transaction(b.operations).map_err(db_error)?;
    Ok(Json(json!({"committed":true,"operations":count})))
}

fn build_router(state: ApiState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/stats", get(database_stats))
        .route("/v1/kv", get(list_values))
        .route("/v1/kv/page", get(list_values_page))
        .route("/v1/kv/{key}", get(get_value).put(put_value).delete(delete_value))
        .route("/v1/tables", get(list_tables).post(create_table))
        .route("/v1/tables/{name}", get(get_table))
        .route("/v1/tables/{name}/rows", get(list_rows).post(insert_row))
        .route("/v1/tables/{name}/rows/page", get(list_rows_page))
        .route("/v1/tables/{name}/rows/{id}", put(update_row).delete(delete_row))
        .route("/v1/tables/{name}/indexes", axum::routing::post(create_index))
        .route("/v1/tables/{name}/indexes/{column}/lookup", axum::routing::post(lookup_index))
        .route("/v1/query", axum::routing::post(execute_query))
        .route("/v1/transaction", axum::routing::post(execute_transaction))
        .route("/v1/databases/{database}/stats", get(tenant_database_stats))
        .route("/v1/databases/{database}/kv", get(tenant_list))
        .route("/v1/databases/{database}/kv/page", get(tenant_list_page))
        .route("/v1/databases/{database}/kv/{key}", get(tenant_get).put(tenant_put).delete(tenant_delete))
        .route("/v1/databases/{database}/tables", get(tenant_tables).post(tenant_create_table))
        .route("/v1/databases/{database}/tables/{table}", get(tenant_get_table))
        .route("/v1/databases/{database}/tables/{table}/rows", get(tenant_rows).post(tenant_insert_row))
        .route("/v1/databases/{database}/tables/{table}/rows/page", get(tenant_rows_page))
        .route("/v1/databases/{database}/tables/{table}/rows/{id}", put(tenant_update_row).delete(tenant_delete_row))
        .route("/v1/databases/{database}/tables/{table}/indexes", axum::routing::post(tenant_create_index))
        .route("/v1/databases/{database}/tables/{table}/indexes/{column}/lookup", axum::routing::post(tenant_lookup_index))
        .route("/v1/databases/{database}/query", axum::routing::post(tenant_query))
        .route("/v1/databases/{database}/transaction", axum::routing::post(tenant_transaction))
        .layer(DefaultBodyLimit::max(25 * 1024 * 1024))
        .with_state(state)
}

pub async fn serve(path: PathBuf, bind: String) -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("SDB_API_TOKEN")
        .map_err(|_| "SDB_API_TOKEN must be set before starting the API")?;
    if token.len() < 32 {
        return Err("SDB_API_TOKEN must contain at least 32 characters".into());
    }
    let data_dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new(".")).join("sdb-databases");
    std::fs::create_dir_all(&data_dir)?;
    let mut tenant_tokens = HashMap::new();
    for entry in std::env::var("SDB_DATABASE_TOKENS").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        let (name, secret) = entry.split_once('=').ok_or("SDB_DATABASE_TOKENS entries must use database=token")?;
        if !valid_database_name(name) || secret.len() < 32 || tenant_tokens.insert(name.to_owned(),secret.to_owned()).is_some() {
            return Err("Invalid or duplicate SDB_DATABASE_TOKENS entry".into());
        }
    }
    let db = Database::open(path)?;
    let state = ApiState { db: Arc::new(Mutex::new(db)), token: Arc::new(token), tenant_tokens: Arc::new(tenant_tokens), tenant_dbs: Arc::new(Mutex::new(HashMap::new())), data_dir: Arc::new(data_dir) };
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!("Sandeep Database API listening on {bind}");
    axum::serve(listener, app).await?;
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::{Request, header}};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn test_app() -> (Router, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("api.sdb")).unwrap();
        let state = ApiState { db: Arc::new(Mutex::new(db)), token: Arc::new("t".repeat(48)), tenant_tokens: Arc::new(HashMap::from([("alpha".into(),"a".repeat(48)),("beta".into(),"b".repeat(48))])), tenant_dbs: Arc::new(Mutex::new(HashMap::new())), data_dir: Arc::new(dir.path().join("tenants")) };
        (build_router(state), dir)
    }

    #[tokio::test]
    async fn health_is_public_but_database_routes_require_auth() {
        let (app, _dir) = test_app();
        let health = app.clone().oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        let protected = app.oneshot(Request::builder().uri("/v1/kv").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(protected.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn authenticated_stats_report_counts() {
        let (app, _dir) = test_app();
        let auth = format!("Bearer {}", "t".repeat(48));
        let response = app.clone().oneshot(Request::builder().uri("/v1/stats")
            .header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let stats: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(stats["key_count"], 0);
        assert_eq!(stats["table_count"], 0);
        assert_eq!(stats["row_count"], 0);
        assert!(stats["storage_bytes"].as_u64().is_some());
    }

    #[tokio::test]
    async fn authenticated_api_supports_table_and_row_lifecycle() {
        let (app, _dir) = test_app();
        let auth = format!("Bearer {}", "t".repeat(48));
        let create = app.clone().oneshot(Request::builder().method("POST").uri("/v1/tables")
            .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"users","columns":["name","age"]}"#)).unwrap()).await.unwrap();
        assert_eq!(create.status(), StatusCode::CREATED);

        let insert = app.clone().oneshot(Request::builder().method("POST").uri("/v1/tables/users/rows")
            .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"Sandeep","age":21}"#)).unwrap()).await.unwrap();
        assert_eq!(insert.status(), StatusCode::CREATED);
        let body = insert.into_body().collect().await.unwrap().to_bytes();
        let inserted: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(inserted["id"], 1);

        let update = app.clone().oneshot(Request::builder().method("PUT").uri("/v1/tables/users/rows/1")
            .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"age":22}"#)).unwrap()).await.unwrap();
        assert_eq!(update.status(), StatusCode::OK);

        let rows = app.oneshot(Request::builder().uri("/v1/tables/users/rows")
            .header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(rows.status(), StatusCode::OK);
        let body = rows.into_body().collect().await.unwrap().to_bytes();
        let values: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(values[0]["age"], 22);
        assert_eq!(values[0]["_id"], 1);
    }

    #[tokio::test]
    async fn key_value_pagination_filters_prefix_and_returns_page_metadata() {
        let (app, _dir) = test_app();
        let auth = format!("Bearer {}", "t".repeat(48));
        for (key,value) in [("user:1","A"),("user:2","B"),("system:1","C")] {
            let response = app.clone().oneshot(Request::builder().method("PUT").uri(format!("/v1/kv/{key}"))
                .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"value":"{value}"}}"#))).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }
        let response = app.oneshot(Request::builder().uri("/v1/kv/page?prefix=user%3A&limit=1&offset=1")
            .header(header::AUTHORIZATION, auth).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let result: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["items"][0]["key"], "user:2");
        assert_eq!(result["prefix"], "user:");
    }

    #[tokio::test]
    async fn row_pagination_returns_correct_page_and_rejects_invalid_limit() {
        let (app, _dir) = test_app();
        let auth = format!("Bearer {}", "t".repeat(48));
        let create = app.clone().oneshot(Request::builder().method("POST").uri("/v1/tables")
            .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"items","columns":["value"]}"#)).unwrap()).await.unwrap();
        assert_eq!(create.status(), StatusCode::CREATED);

        for value in ["first", "second", "third"] {
            let response = app.clone().oneshot(Request::builder().method("POST").uri("/v1/tables/items/rows")
                .header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(r#"{{"value":"{value}"}}"#))).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::CREATED);
        }

        let page = app.clone().oneshot(Request::builder().uri("/v1/tables/items/rows/page?limit=1&offset=1")
            .header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        let body = page.into_body().collect().await.unwrap().to_bytes();
        let result: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["total"], 3);
        assert_eq!(result["limit"], 1);
        assert_eq!(result["offset"], 1);
        assert_eq!(result["rows"].as_array().unwrap().len(), 1);
        assert_eq!(result["rows"][0]["value"], "second");
        assert_eq!(result["rows"][0]["_id"], 2);

        let invalid = app.oneshot(Request::builder().uri("/v1/tables/items/rows/page?limit=1001")
            .header(header::AUTHORIZATION, auth).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn request_bodies_over_twenty_five_mib_are_rejected() {
        let (app, _dir) = test_app();
        let auth = format!("Bearer {}", "t".repeat(48));
        let body = format!(r#"{{"value":"{}"}}"#, "x".repeat(25 * 1024 * 1024));
        let response = app.oneshot(Request::builder().method("PUT").uri("/v1/kv/large")
            .header(header::AUTHORIZATION, auth).header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body)).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }


    #[tokio::test]
    async fn tenant_database_keys_are_isolated() {
        let (app,_dir)=test_app();
        let req=|token:String,value:&str| Request::builder().method("PUT").uri("/v1/databases/alpha/kv/shared")
            .header(header::AUTHORIZATION,token).header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(format!(r#"{{"value":"{value}"}}"#))).unwrap();
        let ok=app.clone().oneshot(req(format!("Bearer {}","a".repeat(48)),"alpha")).await.unwrap();
        assert_eq!(ok.status(),StatusCode::NO_CONTENT);
        let denied=app.clone().oneshot(req(format!("Bearer {}","b".repeat(48)),"wrong")).await.unwrap();
        assert_eq!(denied.status(),StatusCode::UNAUTHORIZED);
        let read=app.oneshot(Request::builder().uri("/v1/databases/alpha/kv/shared")
            .header(header::AUTHORIZATION,format!("Bearer {}","a".repeat(48))).body(Body::empty()).unwrap()).await.unwrap();
        let body=read.into_body().collect().await.unwrap().to_bytes();
        let value:Value=serde_json::from_slice(&body).unwrap();
        assert_eq!(value["value"],"alpha");
    }

    #[tokio::test]
    async fn authenticated_transaction_commits_multiple_key_changes() {
        let (app,_dir)=test_app();
        let auth=format!("Bearer {}","t".repeat(48));
        let response=app.clone().oneshot(Request::builder().method("POST").uri("/v1/transaction")
            .header(header::AUTHORIZATION,&auth).header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(r#"{"operations":[{"op":"set","key":"one","value":"1"},{"op":"set","key":"two","value":"2"}]}"#)).unwrap()).await.unwrap();
        assert_eq!(response.status(),StatusCode::OK);
        let read=app.oneshot(Request::builder().uri("/v1/kv")
            .header(header::AUTHORIZATION,auth).body(Body::empty()).unwrap()).await.unwrap();
        let body=read.into_body().collect().await.unwrap().to_bytes();
        let values:Value=serde_json::from_slice(&body).unwrap();
        assert_eq!(values.as_array().unwrap().len(),2);
    }

    #[tokio::test]
    async fn tenant_table_rows_and_queries_are_isolated() {
        let (app,_dir)=test_app();
        let alpha=format!("Bearer {}","a".repeat(48));
        let beta=format!("Bearer {}","b".repeat(48));
        let create=app.clone().oneshot(Request::builder().method("POST").uri("/v1/databases/alpha/tables")
            .header(header::AUTHORIZATION,&alpha).header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(r#"{"name":"users","columns":["name"]}"#)).unwrap()).await.unwrap();
        assert_eq!(create.status(),StatusCode::CREATED);
        let insert=app.clone().oneshot(Request::builder().method("POST").uri("/v1/databases/alpha/tables/users/rows")
            .header(header::AUTHORIZATION,&alpha).header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(r#"{"name":"Sandeep"}"#)).unwrap()).await.unwrap();
        assert_eq!(insert.status(),StatusCode::CREATED);
        let query=app.clone().oneshot(Request::builder().method("POST").uri("/v1/databases/alpha/query")
            .header(header::AUTHORIZATION,&alpha).header(header::CONTENT_TYPE,"application/json")
            .body(Body::from(r#"{"statement":"SELECT * FROM users"}"#)).unwrap()).await.unwrap();
        assert_eq!(query.status(),StatusCode::OK);
        let denied=app.clone().oneshot(Request::builder().uri("/v1/databases/alpha/tables")
            .header(header::AUTHORIZATION,&beta).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(denied.status(),StatusCode::UNAUTHORIZED);
        let beta_tables=app.oneshot(Request::builder().uri("/v1/databases/beta/tables")
            .header(header::AUTHORIZATION,&beta).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(beta_tables.status(),StatusCode::OK);
        let body=beta_tables.into_body().collect().await.unwrap().to_bytes();
        let tables:Value=serde_json::from_slice(&body).unwrap();
        assert!(tables.as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_token_is_rejected() {
        let (app, _dir) = test_app();
        let response = app.oneshot(Request::builder().uri("/v1/tables")
            .header(header::AUTHORIZATION, "Bearer wrong").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
