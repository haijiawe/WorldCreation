import fs from 'node:fs';

function parse(path) {
  const buf = fs.readFileSync(path);
  if (buf.subarray(0, 8).toString('latin1') !== 'WCARCH01') throw new Error(`bad magic ${path}`);
  const records = Number(buf.readBigUInt64LE(30));
  let off = 70;
  const rows = [];
  for (let i = 0; i < records; i++) {
    const sequence = buf.readUInt32LE(off); off += 4;
    const tick = Number(buf.readBigUInt64LE(off)); off += 8;
    const kindLen = buf.readUInt32LE(off); off += 4;
    const kind = buf.subarray(off, off + kindLen).toString('utf8'); off += kindLen;
    const actorTag = buf[off++];
    if (actorTag === 1) off += 2;
    else if (actorTag === 2) off += 16;
    else if (actorTag !== 0) throw new Error(`actor tag ${actorTag}`);
    const subject = buf.subarray(off, off + 16).toString('hex'); off += 16;
    const placeFlag = buf[off++];
    if (placeFlag === 1) off += 16;
    else if (placeFlag !== 0) throw new Error(`place flag ${placeFlag}`);
    const payloadLen = buf.readUInt32LE(off); off += 4;
    const payload = buf.subarray(off, off + payloadLen).toString('hex'); off += payloadLen;
    const causeTag = buf[off++];
    if (causeTag === 1 || causeTag === 2 || causeTag === 3) {
      const len = buf.readUInt32LE(off); off += 4 + len;
    } else if (causeTag !== 0) throw new Error(`cause tag ${causeTag}`);
    rows.push({ sequence, tick, kind, subject, payload });
  }
  return { rows, through: buf.readUInt32LE(26) };
}

const a = parse(process.argv[2]);
const b = parse(process.argv[3]);
const limit = Number(process.argv[4] ?? Math.min(a.rows.length, b.rows.length));
console.log(JSON.stringify({ aRecords: a.rows.length, bRecords: b.rows.length, compared: Math.min(limit, a.rows.length, b.rows.length), aThrough: a.through, bThrough: b.through }));
let mismatches = 0;
for (let i = 0; i < Math.min(limit, a.rows.length, b.rows.length); i++) {
  const x = a.rows[i];
  const y = b.rows[i];
  if (x.sequence !== y.sequence || x.tick !== y.tick || x.kind !== y.kind || x.subject !== y.subject || x.payload !== y.payload) {
    mismatches += 1;
    if (mismatches <= 10) console.log('mismatch', i, x, y);
  }
}
console.log(JSON.stringify({ mismatches }));
if (mismatches > 0) process.exit(1);
