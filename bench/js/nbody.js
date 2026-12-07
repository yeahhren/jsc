function energy(b) {
  let e = 0;
  for (let i = 0; i < b.length; i++) {
    const p = b[i];
    e += 0.5 * p.m * (p.vx * p.vx + p.vy * p.vy + p.vz * p.vz);
  }
  return e;
}
function advance(b, dt) {
  for (let i = 0; i < b.length; i++) {
    const p = b[i];
    for (let j = i + 1; j < b.length; j++) {
      const q = b[j];
      const dx = p.x - q.x, dy = p.y - q.y, dz = p.z - q.z;
      const d2 = dx * dx + dy * dy + dz * dz;
      const mag = dt / (d2 * Math.sqrt(d2));
      p.vx -= dx * q.m * mag; p.vy -= dy * q.m * mag; p.vz -= dz * q.m * mag;
      q.vx += dx * p.m * mag; q.vy += dy * p.m * mag; q.vz += dz * p.m * mag;
    }
  }
  for (let i = 0; i < b.length; i++) { const p = b[i]; p.x += dt * p.vx; p.y += dt * p.vy; p.z += dt * p.vz; }
}
const bodies = [];
for (let i = 0; i < 5; i++) bodies.push({ x: i, y: i * 0.5, z: -i, vx: 0.1 * i, vy: 0.2, vz: -0.1, m: 1 + i });
const t = Date.now();
for (let i = 0; i < 2000000; i++) advance(bodies, 0.01);
console.log("nbody", energy(bodies).toFixed(6), Date.now() - t);
