import fs from 'node:fs';

const path = process.argv[2];
const buf = fs.readFileSync(path);
const magic = buf.subarray(0, 8).toString('latin1');
if (magic !== 'WCARCH01') throw new Error(`bad magic ${magic}`);
const records = Number(buf.readBigUInt64LE(30));
let off = 70;
const counts = new Map();
for (let i = 0; i < records; i++) {
  off += 4 + 8;
  const kindLen = buf.readUInt32LE(off); off += 4;
  const kind = buf.subarray(off, off + kindLen).toString('utf8'); off += kindLen;
  counts.set(kind, (counts.get(kind) ?? 0) + 1);
  const actorTag = buf[off++];
  if (actorTag === 1) off += 2;
  else if (actorTag === 2) off += 16;
  else if (actorTag !== 0) throw new Error(`actor tag ${actorTag} at record ${i}`);
  off += 16;
  const placeFlag = buf[off++];
  if (placeFlag === 1) off += 16;
  else if (placeFlag !== 0) throw new Error(`place flag ${placeFlag}`);
  const payloadLen = buf.readUInt32LE(off); off += 4 + payloadLen;
  const causeTag = buf[off++];
  if (causeTag === 1 || causeTag === 2 || causeTag === 3) {
    const len = buf.readUInt32LE(off); off += 4 + len;
  } else if (causeTag !== 0) throw new Error(`cause tag ${causeTag}`);
}
console.log(JSON.stringify({
  format: buf.readUInt16LE(8),
  through: buf.readUInt32LE(26),
  records,
  kinds: [...counts.entries()].sort((a, b) => b[1] - a[1]),
}, null, 2));
