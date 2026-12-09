import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..', '..');
const isWin = process.platform === 'win32';
const exeExt = isWin ? '.exe' : '';
const triple = isWin ? 'x86_64-pc-windows-msvc' : null;
const serverFiles = new Set(['http/server.js', 'http/fastify_server.js']);

function parseArgs(argv) {
  const o = {
    filter: '',
    runtimes: ['bun', 'node', 'overture'],
    ms: 1200,
    fileTimeout: 600,
    caseTimeout: 120,
    out: path.join(here, 'results.json'),
    md: '',
    http: true,
    micro: true,
    list: false,
    loadDuration: 5,
    loadWarmup: 2,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === '--filter') o.filter = next();
    else if (a === '--runtimes') o.runtimes = next().split(',');
    else if (a === '--ms') o.ms = Number(next());
    else if (a === '--file-timeout') o.fileTimeout = Number(next());
    else if (a === '--case-timeout') o.caseTimeout = Number(next());
    else if (a === '--out') o.out = path.resolve(next());
    else if (a === '--md') o.md = path.resolve(next());
    else if (a === '--no-http') o.http = false;
    else if (a === '--http-only') o.micro = false;
    else if (a === '--list') o.list = true;
    else if (a === '--load-duration') o.loadDuration = Number(next());
    else if (a === '--load-warmup') o.loadWarmup = Number(next());
    else if (a === '--help' || a === '-h') {
      console.log(
        'usage: node run.mjs [--filter substr] [--runtimes bun,node,overture] [--ms N] [--no-http] [--http-only]\n' +
          '                    [--out results.json] [--md file.md] [--file-timeout s] [--case-timeout s]\n' +
          '                    [--load-duration s] [--load-warmup s] [--list]\n' +
          'env: OVERTURE_EXE, LOADGEN_EXE, BENCH_NODE_MODULES'
      );
      process.exit(0);
    } else {
      console.error('unknown argument ' + a);
      process.exit(2);
    }
  }
  return o;
}

function findUp(rel) {
  let dir = repoRoot;
  for (;;) {
    const p = path.join(dir, rel);
    if (fs.existsSync(p)) return p;
    const parent = path.dirname(dir);
    if (parent === dir) return null;
    dir = parent;
  }
}

function findBinary(name) {
  const rels = [];
  if (triple) rels.push(path.join('target', triple, 'release', name + exeExt));
  rels.push(path.join('target', 'release', name + exeExt));
  for (const r of rels) {
    const p = findUp(r);
    if (p) return p;
  }
  return null;
}

function probeVersion(cmd, args) {
  try {
    const r = spawnSync(cmd, args, { encoding: 'utf8', windowsHide: true, timeout: 15000 });
    if (r.status !== 0 || r.error) return null;
    return (r.stdout || r.stderr || '').trim().split(/\r?\n/)[0] || 'unknown';
  } catch {
    return null;
  }
}

function killTree(pid) {
  if (!pid) return;
  try {
    if (isWin) spawnSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true });
    else process.kill(pid, 'SIGKILL');
  } catch {}
}

function exec(cmd, args, { env = {}, timeoutMs, cwd = repoRoot }) {
  return new Promise((resolve) => {
    let out = '';
    let err = '';
    let timedOut = false;
    let finished = false;
    let child;
    const finish = (code, extra = {}) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      resolve({ code, stdout: out, stderr: err, timedOut, ...extra });
    };
    try {
      child = spawn(cmd, args, { env: { ...process.env, ...env }, cwd, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    } catch (e) {
      resolve({ code: -1, stdout: '', stderr: String(e.message), timedOut: false });
      return;
    }
    const timer = setTimeout(() => {
      timedOut = true;
      killTree(child.pid);
      setTimeout(() => finish(-1), 3000);
    }, timeoutMs);
    child.stdout.on('data', (d) => (out += d));
    child.stderr.on('data', (d) => (err += d));
    child.on('error', (e) => finish(-1, { stderr: err + String(e.message) }));
    child.on('close', (code) => finish(code));
  });
}

function stripAnsi(s) {
  return s.replace(/\x1b\[[0-9;]*m/g, '');
}

function errorLine(res, fallback) {
  const lines = stripAnsi(res.stderr + '\n' + res.stdout)
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('{"name"'));
  const hit = lines.find((l) => /(error|panic|exception|fatal|unsupported|not (defined|a function|implemented|supported))/i.test(l));
  const line = hit || lines[lines.length - 1] || fallback;
  return line.length > 220 ? line.slice(0, 217) + '...' : line;
}

function parseResults(stdout) {
  const results = new Map();
  for (const raw of stdout.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line.startsWith('{')) continue;
    try {
      const o = JSON.parse(line);
      if (!o || typeof o.name !== 'string') continue;
      if (typeof o.ops_per_sec === 'number') results.set(o.name, { ops_per_sec: o.ops_per_sec, ns_per_op: o.ns_per_op });
      else if (o.error) results.set(o.name, { error: String(o.error) });
    } catch {}
  }
  return results;
}

function discover(filter) {
  const files = [];
  for (const area of fs.readdirSync(here, { withFileTypes: true })) {
    if (!area.isDirectory() || area.name === 'node_modules') continue;
    for (const f of fs.readdirSync(path.join(here, area.name))) {
      const rel = area.name + '/' + f;
      if (!f.endsWith('.js') || serverFiles.has(rel)) continue;
      if (filter && !rel.includes(filter)) continue;
      files.push(rel);
    }
  }
  return files.sort();
}

function freePort() {
  return new Promise((resolve, reject) => {
    const s = net.createServer();
    s.on('error', reject);
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
  });
}

const built = new Map();

function runtimeCommand(rt, file) {
  if (rt.name === 'overture') {
    let exe = built.get(file);
    if (!exe) {
      const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ovb-'));
      exe = path.join(dir, 'bench' + (process.platform === 'win32' ? '.exe' : ''));
      const r = spawnSync(rt.exe, ['build', file, '-o', exe], { stdio: 'ignore' });
      if (r.status !== 0) exe = null;
      built.set(file, exe || false);
    }
    if (exe) return [exe, []];
    return [rt.exe, ['run', '--jit', file]];
  }
  return [rt.exe, [file]];
}

async function runMicro(rts, files, opts, table) {
  for (const rel of files) {
    const file = path.join(here, rel);
    const perRt = {};
    for (const rt of rts) {
      const started = Date.now();
      const [cmd, args] = runtimeCommand(rt, file);
      const res = await exec(cmd, args, { env: { BENCH_MS: String(opts.ms) }, timeoutMs: opts.fileTimeout * 1000 });
      const got = parseResults(res.stdout);
      perRt[rt.name] = { res, got };
      process.stderr.write(`[${rel}] ${rt.name}: ${got.size} results in ${((Date.now() - started) / 1000).toFixed(1)}s${res.timedOut ? ' (timeout)' : ''}\n`);
    }
    const names = [];
    for (const rt of rts) for (const n of perRt[rt.name].got.keys()) if (!names.includes(n)) names.push(n);
    if (names.length === 0) {
      names.push(rel);
      for (const rt of rts) {
        const { res, got } = perRt[rt.name];
        const whole = res.timedOut ? `timeout after ${opts.fileTimeout}s` : `exit code ${res.code}`;
        got.set(rel, { error: res.timedOut ? whole : errorLine(res, whole) });
      }
    }
    for (const rt of rts) {
      const { res, got } = perRt[rt.name];
      const whole = res.timedOut ? `timeout after ${opts.fileTimeout}s` : `exit code ${res.code}`;
      const missing = names.filter((n) => !got.has(n));
      const noOutput = got.size === 0 && res.timedOut;
      let abort = null;
      for (const name of missing) {
        if (abort) {
          got.set(name, { error: abort });
          continue;
        }
        const [cmd, args] = runtimeCommand(rt, file);
        const r = await exec(cmd, args, { env: { BENCH_MS: String(opts.ms), BENCH_ONLY: name }, timeoutMs: opts.caseTimeout * 1000 });
        const one = parseResults(r.stdout);
        if (one.has(name)) got.set(name, one.get(name));
        else {
          const msg = r.timedOut ? `timeout after ${opts.caseTimeout}s` : errorLine(r, whole);
          got.set(name, { error: msg });
          if (noOutput && r.timedOut) abort = msg;
        }
      }
    }
    for (const name of names) {
      const row = table.get(name) || { name, file: rel, area: rel.split('/')[0] };
      for (const rt of rts) row[rt.name] = perRt[rt.name].got.get(name) || { error: 'not run' };
      table.set(name, row);
    }
  }
}

function startServer(rt, file, port, extraEnv) {
  return new Promise((resolve) => {
    const [cmd, args] = runtimeCommand(rt, file);
    let err = '';
    let out = '';
    let settled = false;
    const child = spawn(cmd, args, { env: { ...process.env, PORT: String(port), ...extraEnv }, cwd: repoRoot, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    const done = (ok, msg) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({ child, ok, msg });
    };
    const timer = setTimeout(() => done(false, 'server did not report listening within 30s'), 30000);
    child.stdout.on('data', (d) => {
      out += d;
      if (/listening/.test(out)) done(true);
    });
    child.stderr.on('data', (d) => (err += d));
    child.on('error', (e) => done(false, String(e.message)));
    child.on('exit', (code) => done(false, errorLine({ stderr: err, stdout: out }, `server exited with code ${code}`)));
  });
}

async function runHttp(rts, opts, table, loadgen) {
  const modulesDir = process.env.BENCH_NODE_MODULES || path.join(here, 'node_modules');
  const hasFastify = fs.existsSync(path.join(modulesDir, 'fastify'));
  const servers = [{ id: 'server', rel: 'http/server.js' }];
  if (hasFastify) servers.push({ id: 'fastify', rel: 'http/fastify_server.js' });
  else process.stderr.write('fastify not found; skipping fastify server benchmarks\n');
  const loads = [
    { suffix: 'hello_c64', conns: 64, pipeline: 1 },
    { suffix: 'hello_c32_p8', conns: 32, pipeline: 8 },
  ];
  for (const s of servers) {
    for (const rt of rts) {
      const port = await freePort();
      const started = await startServer(rt, path.join(here, s.rel), port, { BENCH_NODE_MODULES: modulesDir });
      for (const l of loads) {
        const name = `http.${s.id}_${l.suffix}`;
        const row = table.get(name) || { name, file: s.rel, area: 'http' };
        table.set(name, row);
        if (!started.ok) {
          row[rt.name] = { error: started.msg };
          continue;
        }
        const args = [
          '--url', `http://127.0.0.1:${port}/`,
          '-c', String(l.conns),
          '-p', String(l.pipeline),
          '-d', String(opts.loadDuration),
          '-w', String(opts.loadWarmup),
          '--timeout', '5',
        ];
        const r = await exec(loadgen, args, { timeoutMs: (opts.loadDuration + opts.loadWarmup + 40) * 1000 });
        let parsed = null;
        try {
          parsed = JSON.parse(r.stdout.trim().split(/\r?\n/).pop());
        } catch {}
        if (!parsed) row[rt.name] = { error: r.timedOut ? 'loadgen timeout' : errorLine(r, 'loadgen produced no output') };
        else if (parsed.total === 0) row[rt.name] = { error: `no successful responses (errors=${parsed.errors})` };
        else {
          row[rt.name] = {
            ops_per_sec: parsed.rps,
            ns_per_op: 1e9 / parsed.rps,
            p50_ms: parsed.p50_ms,
            p99_ms: parsed.p99_ms,
            errors: parsed.errors,
            non2xx: parsed.non2xx,
          };
        }
        process.stderr.write(`[${name}] ${rt.name}: ${parsed ? parsed.rps + ' rps' : 'FAIL'}\n`);
        if (started.child.exitCode !== null) {
          for (const rest of loads.slice(loads.indexOf(l) + 1)) {
            const n2 = `http.${s.id}_${rest.suffix}`;
            const r2 = table.get(n2) || { name: n2, file: s.rel, area: 'http' };
            r2[rt.name] = { error: 'server exited during load' };
            table.set(n2, r2);
          }
          break;
        }
      }
      killTree(started.child.pid);
    }
  }
}

function fmt(n) {
  if (n >= 1e9) return (n / 1e9).toFixed(2) + 'G';
  if (n >= 1e6) return (n / 1e6).toFixed(2) + 'M';
  if (n >= 1e3) return (n / 1e3).toFixed(1) + 'k';
  if (n >= 10) return n.toFixed(0);
  return n.toFixed(2);
}

function cell(r) {
  if (!r) return '-';
  if (r.error) return 'FAIL';
  return fmt(r.ops_per_sec);
}

function ratio(a, b) {
  if (!a || !b || a.error || b.error || !(b.ops_per_sec > 0)) return null;
  return a.ops_per_sec / b.ops_per_sec;
}

function ratioCell(x) {
  if (x === null) return '-';
  const s = x.toFixed(2) + 'x';
  return x < 1 ? `**${s}** (slower)` : s;
}

function geomean(xs) {
  if (!xs.length) return null;
  return Math.exp(xs.reduce((a, b) => a + Math.log(b), 0) / xs.length);
}

function render(rows, meta, rts) {
  const names = rts.map((r) => r.name);
  const out = [];
  out.push('# Compatibility benchmark results');
  out.push('');
  out.push(`Date: ${meta.date}. Host: ${meta.host}. Per-case budget: ${meta.ms} ms.`);
  out.push('');
  out.push('Runtimes: ' + rts.map((r) => `${r.name} ${r.version}`).join(', ') + '.');
  out.push('');
  out.push('Values are operations per second (higher is better). The ratio is overture divided by bun; values below 1 are flagged.');
  out.push('');
  const cols = ['benchmark', ...names, 'overture/bun'];
  out.push('| ' + cols.join(' | ') + ' |');
  out.push('|' + cols.map((c, i) => (i === 0 ? ' --- ' : ' ---: ')).join('|') + '|');
  for (const row of rows) {
    out.push('| ' + [row.name, ...names.map((n) => cell(row[n])), ratioCell(row.ratio_bun)].join(' | ') + ' |');
  }
  out.push('');
  const rated = rows.filter((r) => r.ratio_bun !== null);
  if (rated.length) {
    const slowest = [...rated].sort((a, b) => a.ratio_bun - b.ratio_bun).slice(0, 15);
    out.push('## 15 slowest benchmarks relative to bun');
    out.push('');
    out.push('| # | benchmark | bun | overture | overture/bun |');
    out.push('| ---: | --- | ---: | ---: | ---: |');
    slowest.forEach((r, i) => out.push(`| ${i + 1} | ${r.name} | ${cell(r.bun)} | ${cell(r.overture)} | ${ratioCell(r.ratio_bun)} |`));
    out.push('');
    const areas = new Map();
    for (const r of rated) {
      if (!areas.has(r.area)) areas.set(r.area, []);
      areas.get(r.area).push(r.ratio_bun);
    }
    const areaRows = [...areas.entries()].map(([area, xs]) => ({ area, g: geomean(xs), n: xs.length, min: Math.min(...xs) })).sort((a, b) => a.g - b.g);
    out.push('## Areas by geometric mean of overture/bun');
    out.push('');
    out.push('| area | cases | geomean | worst case |');
    out.push('| --- | ---: | ---: | ---: |');
    for (const a of areaRows) out.push(`| ${a.area} | ${a.n} | ${ratioCell(a.g)} | ${ratioCell(a.min)} |`);
    out.push('');
    const slower = rated.filter((r) => r.ratio_bun < 1).length;
    const ahead = rated.filter((r) => r.ratio_bun >= 1).length;
    const goal = rated.filter((r) => r.ratio_bun >= 2).length;
    out.push(`Summary: ${rated.length} comparable benchmarks; ${slower} slower than bun, ${ahead} at least on par, ${goal} meet the 2x goal. Overall geomean ${geomean(rated.map((r) => r.ratio_bun)).toFixed(3)}x.`);
    out.push('');
  }
  for (const n of names) {
    const fails = rows.filter((r) => r[n] && r[n].error);
    if (!fails.length) continue;
    out.push(`## Failures on ${n}`);
    out.push('');
    out.push('| benchmark | error |');
    out.push('| --- | --- |');
    for (const r of fails) out.push(`| ${r.name} | ${r[n].error.replace(/\|/g, '\\|')} |`);
    out.push('');
  }
  return out.join('\n');
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const rts = [];
  for (const name of opts.runtimes) {
    if (name === 'overture') {
      const exe = process.env.OVERTURE_EXE || findBinary('overture');
      if (!exe || !fs.existsSync(exe)) {
        console.error('overture binary not found; set OVERTURE_EXE');
        continue;
      }
      rts.push({ name, exe, version: probeVersion(exe, ['--version']) || 'unknown' });
    } else {
      const v = probeVersion(name, ['--version']);
      if (!v) {
        console.error(`${name} not installed; skipping`);
        continue;
      }
      rts.push({ name, exe: name, version: v });
    }
  }
  if (!rts.length) {
    console.error('no runtimes available');
    process.exit(1);
  }
  const files = opts.micro ? discover(opts.filter) : [];
  if (opts.list) {
    console.log(files.join('\n'));
    return;
  }
  const table = new Map();
  if (opts.micro) await runMicro(rts, files, opts, table);
  if (opts.http && (!opts.filter || 'http'.includes(opts.filter) || opts.filter.startsWith('http'))) {
    let loadgen = process.env.LOADGEN_EXE || findBinary('loadgen');
    if (!loadgen) {
      const args = ['build', '--release', '-p', 'overture-loadgen'];
      if (triple) args.push('--target', triple);
      process.stderr.write('building loadgen\n');
      const b = spawnSync('cargo', triple ? [`+stable-${triple}`, ...args] : args, {
        cwd: repoRoot,
        stdio: 'inherit',
        env: { ...process.env, CARGO_TARGET_DIR: path.join(repoRoot, 'target') },
      });
      loadgen = b.status === 0 ? findBinary('loadgen') : null;
    }
    if (!loadgen) console.error('loadgen unavailable; skipping http server benchmarks');
    else await runHttp(rts, opts, table, loadgen);
  }
  const rows = [...table.values()].sort((a, b) => (a.area === b.area ? a.name.localeCompare(b.name) : a.area.localeCompare(b.area)));
  for (const r of rows) {
    r.ratio_bun = ratio(r.overture, r.bun);
    r.ratio_node = ratio(r.overture, r.node);
  }
  const meta = {
    date: new Date().toISOString().slice(0, 10),
    host: `${os.type()} ${os.release()} ${os.arch()}, ${os.cpus().length} logical cpus`,
    ms: opts.ms,
    runtimes: Object.fromEntries(rts.map((r) => [r.name, r.version])),
  };
  fs.writeFileSync(opts.out, JSON.stringify({ meta, results: rows }, null, 2) + '\n');
  const md = render(rows, meta, rts);
  console.log(md);
  if (opts.md) fs.writeFileSync(opts.md, md + '\n');
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
