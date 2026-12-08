"use strict";
const info = JSON.parse(__host.op("os.info")());
const isWin = info.platform === "win32";
const os = {
  EOL: isWin ? "\r\n" : "\n",
  devNull: isWin ? "\\\\.\\nul" : "/dev/null",
  arch: () => info.arch,
  platform: () => info.platform,
  type: () => (isWin ? "Windows_NT" : info.platform === "darwin" ? "Darwin" : "Linux"),
  release: () => "10.0.0",
  version: () => "overture",
  machine: () => (info.arch === "x64" ? "x86_64" : info.arch === "arm64" ? "arm64" : info.arch),
  hostname: () => info.hostname,
  homedir: () => info.homedir,
  tmpdir: () => info.tmpdir,
  endianness: () => "LE",
  uptime: () => __host.op("os.info") && JSON.parse(__host.op("os.info")()).uptime,
  totalmem: () => JSON.parse(__host.op("os.info")()).totalmem,
  freemem: () => JSON.parse(__host.op("os.info")()).freemem,
  availableParallelism: () => info.cpus,
  cpus: () => Array.from({ length: info.cpus }, () => ({ model: "cpu", speed: 0, times: { user: 0, nice: 0, sys: 0, idle: 0, irq: 0 } })),
  loadavg: () => [0, 0, 0],
  networkInterfaces: () => ({}),
  userInfo: () => ({ uid: -1, gid: -1, username: info.username, homedir: info.homedir, shell: null }),
  getPriority: () => 0,
  setPriority: () => {},
  constants: { signals: { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGKILL: 9, SIGTERM: 15 }, errno: {}, priority: {} },
};
module.exports = os;
