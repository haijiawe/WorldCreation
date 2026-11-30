// 解析 WCARCH01，列出某类事件；用于 R18 默认年/第二年/五年探针的死因证据。
import fs from "node:fs";

function parse(path) {
  const buf = fs.readFileSync(path);
  if (buf.subarray(0, 8).toString("latin1") !== "WCARCH01") throw new Error(`bad magic ${path}`);
  const records = Number(buf.readBigUInt64LE(30));
  let off = 70;
  const rows = [];
  for (let i = 0; i < records; i++) {
    const sequence = buf.readUInt32LE(off); off += 4;
    const tick = Number(buf.readBigUInt64LE(off)); off += 8;
    const kindLen = buf.readUInt32LE(off); off += 4;
    const kind = buf.subarray(off, off + kindLen).toString("utf8"); off += kindLen;
    const actorTag = buf[off++];
    let actor = null;
    if (actorTag === 1) {
      actor = buf.readUInt16LE(off).toString();
      off += 2;
    } else if (actorTag === 2) {
      actor = buf.subarray(off, off + 16).toString("hex");
      off += 16;
    } else if (actorTag !== 0) throw new Error(`actor tag ${actorTag}`);
    const subject = buf.subarray(off, off + 16).toString("hex"); off += 16;
    const placeFlag = buf[off++];
    if (placeFlag === 1) off += 16;
    else if (placeFlag !== 0) throw new Error(`place flag ${placeFlag}`);
    const payloadLen = buf.readUInt32LE(off); off += 4;
    const payload = buf.subarray(off, off + payloadLen).toString("hex"); off += payloadLen;
    const causeTag = buf[off++];
    if (causeTag === 1 || causeTag === 2 || causeTag === 3) {
      const len = buf.readUInt32LE(off); off += 4 + len;
    } else if (causeTag !== 0) throw new Error(`cause tag ${causeTag}`);
    rows.push({ sequence, tick, kind, actor, subject, payload });
  }
  return { rows, through: buf.readUInt32LE(26) };
}

const parsed = parse(process.argv[2]);
const kinds = process.argv.slice(3);
const byKind = {};
for (const kind of kinds) {
  const rows = parsed.rows.filter((row) => row.kind === kind);
  byKind[kind] = { count: rows.length, rows: rows.slice(0, 40) };
}
console.log(JSON.stringify({ through: parsed.through, records: parsed.rows.length, byKind }, null, 2));
