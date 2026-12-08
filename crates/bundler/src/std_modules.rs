pub fn get(name: &str) -> Option<&'static str> {
    match name {
        _ => None,
    }
}

pub fn unimplemented(name: &str) -> String {
    format!(
        "var __name = {};\nmodule.exports = new Proxy({{}}, {{ get: function (t, k) {{ if (k === \"__esModule\" || typeof k === \"symbol\") return undefined; throw new Error(__name + \" is not implemented yet (accessed \" + String(k) + \")\"); }} }});\n",
        crate::esm::quote(name)
    )
}
