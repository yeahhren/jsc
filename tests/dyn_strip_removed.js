const key = ["locale", "Compare"].join("");
const other = ["code", "Point", "At"].join("");
function probe(v, k) {
  try {
    const f = v[k];
    return typeof f === "function" ? "callable" : "missing";
  } catch (e) {
    return e instanceof TypeError && e.message.includes("was removed from this executable") && e.message.includes("--no-strip") ? "callable" : "wrong error " + e.message;
  }
}
console.log(probe("abc", key));
console.log(probe("abc", other));
console.log(probe({}, "notABuiltin"));
console.log("ok");
