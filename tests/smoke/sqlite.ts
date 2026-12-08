import { Database } from "bun:sqlite";
const db = new Database(":memory:");
db.exec("create table t (id integer primary key, name text, score real, data blob)");
const ins = db.prepare("insert into t (name, score, data) values ($name, ?2, ?3)");
console.log(db.run("insert into t (name, score) values (?, ?)", "a", 1.5));
console.log(db.query("insert into t (name, score, data) values (:n, :s, :d)").run({ n: "b", s: 2, d: new Uint8Array([1, 2, 3]) }));
console.log(db.query("select * from t").all());
console.log(db.query("select name from t where id = ?").get(2));
console.log(db.query("select id, name from t").values());
console.log(db.query("select * from t where id = 99").get());
const tx = db.transaction((names: string[]) => { for (const n of names) db.run("insert into t (name) values (?)", n); if (names.includes("bad")) throw new Error("rollback"); });
tx(["x", "y"]);
try { tx(["z", "bad"]); } catch (e) { console.log("caught", (e as Error).message); }
console.log(db.query("select count(*) as c from t").get());
class Row { id!: number; name!: string; hi() { return this.name + "!"; } }
console.log(db.query("select id, name from t limit 1").as(Row).get()!.hi());
try { db.exec("select * from nope"); } catch (e) { console.log((e as Error).name, (e as Error).message); }
console.log(db.serialize().length > 0);
db.close();
