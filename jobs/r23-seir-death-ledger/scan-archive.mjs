import fs from 'node:fs';

const p = process.argv[2] || 'jobs/r23-seir-death-ledger/world-28/narrative-archive.bin';
const b = fs.readFileSync(p);
const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
let o = 0;
const u8 = () => b[o++];
const u16 = () => {
  const v = dv.getUint16(o, true);
  o += 2;
  return v;
};
const u32 = () => {
  const v = dv.getUint32(o, true);
  o += 4;
  return v;
};
const u64 = () => {
  const v = Number(dv.getBigUint64(o, true));
  o += 8;
  return v;
};

o = 8;
const format = u16();
const world = b.subarray(o, o + 16).toString('hex');
o += 16;
const through = u32();
const records = Number(dv.getBigUint64(o, true));
o += 8 + 32;
console.log({ magic: b.subarray(0, 8).toString(), format, world, through, records, offset: o });

const counts = {};
const censuses = [];
const seirEvents = [];
let n = 0;
while (o < b.length && n < records) {
  const sequence = u32();
  const tick = u64();
  const klen = u32();
  const kind = b.subarray(o, o + klen).toString();
  o += klen;
  const tag = u8();
  if (tag === 0) {
    // 用户
  } else if (tag === 1) {
    o += 2;
  } else if (tag === 2) {
    o += 16;
  } else {
    throw new Error(`actor ${tag} at ${o}`);
  }
  o += 16;
  const placeFlag = u8();
  if (placeFlag === 1) o += 16;
  else if (placeFlag !== 0) throw new Error(`place ${placeFlag}`);
  const plen = u32();
  const payload = Buffer.from(b.subarray(o, o + plen));
  o += plen;
  const causeTag = u8();
  if (causeTag !== 0) {
    const idlen = u32();
    o += idlen;
  }
  counts[kind] = (counts[kind] || 0) + 1;
  n += 1;
  if (kind.startsWith('seir.')) {
    if (kind === 'seir.census') {
      censuses.push({
        tick,
        day: payload.readUInt32LE(0),
        s: payload.readUInt32LE(4),
        e: payload.readUInt32LE(8),
        i: payload.readUInt32LE(12),
        r: payload.readUInt32LE(16),
        d: payload.readUInt32LE(20),
      });
    } else {
      seirEvents.push({ tick, kind, seq: sequence });
    }
  }
}
console.log('parsed', n, 'offset', o, 'len', b.length, 'seir', {
  transitions: seirEvents.length,
  died: seirEvents.filter((event) => event.kind === 'seir.died').length,
});
console.log('seir census', censuses.length, 'first', censuses[0], 'last', censuses.at(-1));
console.log('max census died', Math.max(0, ...censuses.map((c) => c.d)));
console.log('seir events sample', seirEvents.slice(0, 20));
console.log('death kinds in archive', {
  beingDied: counts['being.died'] || 0,
  deathCause: counts['being.death_cause'] || 0,
});
