import { mkdtempSync, readFileSync, existsSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const t = new Bun.Transpiler({ loader: "ts" });
const js = t.transformSync("const n: number = 1; interface A { x: string } export const f = (a: number): number => a + n;");
console.log("ts stripped:", !js.includes(": number") && !js.includes("interface"), js.includes("export"));

const jsx = new Bun.Transpiler({ loader: "tsx" }).transformSync("export const el = <div id=\"a\">hi</div>;");
console.log("tsx compiled:", !jsx.includes("<div"), jsx.includes("jsx"));

const scan = t.scan("import a from 'x'; import { b } from './y'; export const c = 1; export default function d() {} const z = import('lazy'); const r = require('legacy');");
console.log("imports:", JSON.stringify(scan.imports));
console.log("exports:", JSON.stringify([...scan.exports].sort()));
console.log("scanImports:", t.scanImports("import 'side-effect'; export * from 'star';").map((i: any) => i.path).join(","));

const asyncOut = await new Bun.Transpiler().transform("export const v = 1 + 1;", "js");
console.log("async transform:", asyncOut.includes("export"));

const min = new Bun.Transpiler({ loader: "js", minifyWhitespace: true }).transformSync("function  add( a , b ) {\n  return a + b;\n}\nexport { add };");
console.log("minified:", !min.includes("\n"), min.length < 60);

try { new Bun.Transpiler({ loader: "css" as any }); } catch (e: any) { console.log("bad loader:", e.constructor.name); }
try { t.transformSync("const = ;"); } catch (e: any) { console.log("syntax error:", e.code, typeof e.message); }

const dir = mkdtempSync(join(tmpdir(), "ov-build-"));
const result = await Bun.build({ entrypoints: [join(import.meta.dir, "lib/build_fixture/main.ts")], outdir: dir });
console.log("build:", result.success, result.outputs.length, result.outputs[0].kind, result.outputs[0].path.startsWith(dir), result.outputs[0].hash.length);
const text = await result.outputs[0].text();
console.log("artifact text:", text.includes("built:"), existsSync(join(dir, "main.js")));
const lines: string[] = [];
const realLog = console.log;
console.log = (...a: any[]) => { lines.push(a.join(" ")); };
(0, eval)(text);
console.log = realLog;
console.log("bundle runs:", lines.join("|"));

const minified = await Bun.build({ entrypoints: [join(import.meta.dir, "lib/build_fixture/main.ts")], minify: true, naming: "[name]-[hash].[ext]" });
console.log("memory build:", minified.success, /main-[0-9a-f]{16}\.js$/.test(minified.outputs[0].path), (await minified.outputs[0].text()).length < text.length);

const failed = await Bun.build({ entrypoints: [join(import.meta.dir, "lib/build_fixture/missing.ts")], throw: false });
console.log("failed build:", failed.success, failed.outputs.length, failed.logs.length);
try { await Bun.build({ entrypoints: [join(import.meta.dir, "lib/build_fixture/missing.ts")] }); } catch (e: any) { console.log("throws:", e.name, e.logs.length); }
try { await Bun.build({ entrypoints: ["x.ts"], plugins: [] } as any); } catch (e: any) { console.log("unsupported option:", e.constructor.name); }
rmSync(dir, { recursive: true, force: true });
