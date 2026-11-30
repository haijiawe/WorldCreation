import fs from 'node:fs';

const path = process.argv[2];
const filter = process.argv[3] ?? null;
const buf = fs.readFileSync(path);
const magic = buf.subarray(0, 8).toString('latin1');
if (magic !== 'WCARCH01') throw new Error(`bad magic ${magic}`);
const format = buf.readUInt16LE(8);
const world = buf.subarray(10, 26).toString('hex');
const through = buf.readUInt32LE(26);
const records = Number(buf.readBigUInt64LE(30));
let off = 70;
const out = [];
for (let i = 0; i < records; i++) {
  const sequence = buf.readUInt32LE(off); off += 4;
  const tick = Number(buf.readBigUInt64LE(off)); off += 8;
  const kindLen = buf.readUInt32LE(off); off += 4;
  const kind = buf.subarray(off, off + kindLen).toString('utf8'); off += kindLen;
  const actorTag = buf[off++];
  let actor;
  if (actorTag === 0) actor = { tag: 'user' };
  else if (actorTag === 1) { actor = { tag: 'system', id: buf.readUInt16LE(off) }; off += 2; }
  else if (actorTag === 2) { actor = { tag: 'entity', raw: buf.subarray(off, off + 16).toString('hex') }; off += 16; }
  else throw new Error(`actor tag ${actorTag} at record ${i}`);
  const subject = buf.subarray(off, off + 16).toString('hex'); off += 16;
  const placeFlag = buf[off++];
  let place = null;
  if (placeFlag === 1) { place = buf.subarray(off, off + 16).toString('hex'); off += 16; }
  else if (placeFlag !== 0) throw new Error(`place flag ${placeFlag}`);
  const payloadLen = buf.readUInt32LE(off); off += 4;
  const payload = buf.subarray(off, off + payloadLen).toString('hex'); off += payloadLen;
  const causeTag = buf[off++];
  let causedBy = null;
  if (causeTag === 1 || causeTag === 2 || causeTag === 3) {
    const len = buf.readUInt32LE(off); off += 4;
    causedBy = { tag: causeTag, id: buf.subarray(off, off + len).toString('utf8') }; off += len;
  } else if (causeTag !== 0) throw new Error(`cause tag ${causeTag}`);
  const row = { sequence, tick, kind, actor, subject, place, payload, causedBy };
  if (!filter || kind === filter) out.push(row);
}
console.log(JSON.stringify({ format, world, through, records, parsed: out.length, rows: out }, null, 2));
