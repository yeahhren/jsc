use super::{Data, Fault, OpResult};
fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, OpenFlags};
use rustc_hash::FxHashMap;
use std::sync::{Mutex, OnceLock};

struct Registry {
    next: u32,
    conns: FxHashMap<u32, Connection>,
}

fn registry() -> &'static Mutex<Registry> {
    static R: OnceLock<Mutex<Registry>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Registry { next: 1, conns: FxHashMap::default() }))
}

fn fault(e: rusqlite::Error) -> Fault {
    let (code, errno) = match &e {
        rusqlite::Error::SqliteFailure(err, _) => (format!("{:?}", err.code), err.extended_code),
        _ => ("ERR_SQLITE_ERROR".to_string(), 0),
    };
    let mut f = Fault::new(&code, e.to_string());
    f.errno = errno;
    f.syscall = "sqlite".to_string();
    f
}

fn with<R>(a: &[Data], f: impl FnOnce(&Connection) -> Result<R, Fault>) -> Result<R, Fault> {
    let id = arg(a, 0).num()? as u32;
    let reg = registry().lock().unwrap();
    let conn = reg.conns.get(&id).ok_or_else(|| Fault::new("ERR_SQLITE_CLOSED", "Cannot use a closed database"))?;
    f(conn)
}

fn to_sql(d: &Data) -> Sql {
    match d {
        Data::Undef => Sql::Null,
        Data::Bool(b) => Sql::Integer(*b as i64),
        Data::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 9.007199254740992e15 {
                Sql::Integer(*n as i64)
            } else {
                Sql::Real(*n)
            }
        }
        Data::Str(s) => Sql::Text(s.clone()),
        Data::Bytes(b) => Sql::Blob(b.clone()),
        Data::List(_) => Sql::Null,
    }
}

fn from_sql(v: ValueRef) -> Data {
    match v {
        ValueRef::Null => Data::Undef,
        ValueRef::Integer(i) => Data::Num(i as f64),
        ValueRef::Real(r) => Data::Num(r),
        ValueRef::Text(t) => Data::Str(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Data::Bytes(b.to_vec()),
    }
}

fn params(d: &Data) -> Result<Vec<Sql>, Fault> {
    Ok(d.list()?.iter().map(to_sql).collect())
}

fn bind(st: &mut rusqlite::Statement, ps: &[Sql], names: &Data) -> Result<(), Fault> {
    let names = names.list()?;
    for (i, v) in ps.iter().enumerate() {
        let idx = match names.get(i) {
            Some(Data::Str(n)) => {
                let mut found = None;
                for prefix in ["", "$", ":", "@"] {
                    if let Some(ix) = st.parameter_index(&format!("{prefix}{n}")).map_err(fault)? {
                        found = Some(ix);
                        break;
                    }
                }
                match found {
                    Some(ix) => ix,
                    None => continue,
                }
            }
            _ => i + 1,
        };
        st.raw_bind_parameter(idx, v).map_err(fault)?;
    }
    Ok(())
}

pub fn open(a: &[Data]) -> OpResult {
    let path = arg(a, 0).str()?.to_string();
    let mode = arg(a, 1).num().unwrap_or(6.0) as u32;
    let mut flags = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    flags |= if mode & 1 != 0 && mode & 2 == 0 {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else if mode & 4 != 0 {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let conn = if path == ":memory:" || path.is_empty() {
        Connection::open_in_memory_with_flags(flags)
    } else {
        Connection::open_with_flags(&path, flags)
    }
    .map_err(fault)?;
    conn.set_prepared_statement_cache_capacity(256);
    let mut reg = registry().lock().unwrap();
    let id = reg.next;
    reg.next += 1;
    reg.conns.insert(id, conn);
    Ok(Data::Num(id as f64))
}

pub fn close(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    registry().lock().unwrap().conns.remove(&id);
    Ok(Data::Undef)
}

pub fn exec(a: &[Data]) -> OpResult {
    let sql = arg(a, 1).str()?.to_string();
    with(a, |c| c.execute_batch(&sql).map_err(fault))?;
    Ok(Data::Undef)
}

pub fn run(a: &[Data]) -> OpResult {
    let sql = arg(a, 1).str()?.to_string();
    let ps = params(arg(a, 2))?;
    let names = arg(a, 3).clone();
    with(a, |c| {
        let mut st = c.prepare_cached(&sql).map_err(fault)?;
        bind(&mut st, &ps, &names)?;
        let changes = st.raw_execute().map_err(fault)?;
        Ok(Data::List(vec![Data::Num(changes as f64), Data::Num(c.last_insert_rowid() as f64)]))
    })
}

pub fn query(a: &[Data]) -> OpResult {
    let sql = arg(a, 1).str()?.to_string();
    let ps = params(arg(a, 2))?;
    let names_arg = arg(a, 3).clone();
    let limit = match arg(a, 4) {
        Data::Num(n) if *n >= 0.0 => *n as usize,
        _ => usize::MAX,
    };
    with(a, |c| {
        let mut st = c.prepare_cached(&sql).map_err(fault)?;
        let names: Vec<Data> = st.column_names().iter().map(|n| Data::Str(n.to_string())).collect();
        let n = names.len();
        let pnames = names_arg.clone();
        bind(&mut st, &ps, &pnames)?;
        let mut rows = st.raw_query();
        let mut out = Vec::new();
        while out.len() < limit {
            let Some(row) = rows.next().map_err(fault)? else { break };
            let mut r = Vec::with_capacity(n);
            for i in 0..n {
                r.push(from_sql(row.get_ref(i).map_err(fault)?));
            }
            out.push(Data::List(r));
        }
        Ok(Data::List(vec![Data::List(names), Data::List(out)]))
    })
}

pub fn info(a: &[Data]) -> OpResult {
    let sql = arg(a, 1).str()?.to_string();
    with(a, |c| {
        let st = c.prepare_cached(&sql).map_err(fault)?;
        let names: Vec<Data> = st.column_names().iter().map(|n| Data::Str(n.to_string())).collect();
        Ok(Data::List(vec![Data::List(names), Data::Num(st.parameter_count() as f64), Data::Bool(st.readonly())]))
    })
}

pub fn serialize(a: &[Data]) -> OpResult {
    with(a, |c| {
        let dir = std::env::temp_dir().join(format!("overture-sqlite-{}-{}.db", std::process::id(), arg(a, 0).num().unwrap_or(0.0) as u32));
        let _ = std::fs::remove_file(&dir);
        c.execute("VACUUM INTO ?1", [dir.to_string_lossy().as_ref()]).map_err(fault)?;
        let bytes = std::fs::read(&dir).map_err(|e| Fault::new("ERR_SQLITE_ERROR", e.to_string()))?;
        let _ = std::fs::remove_file(&dir);
        Ok(Data::Bytes(bytes))
    })
}

pub fn version(_: &[Data]) -> OpResult {
    Ok(Data::Str(rusqlite::version().to_string()))
}
