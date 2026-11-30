import fs from 'node:fs';

const deathsPath = process.argv[2];
const delvesPath = process.argv[3];
const deaths = JSON.parse(fs.readFileSync(deathsPath, 'utf8')).rows;
const delves = JSON.parse(fs.readFileSync(delvesPath, 'utf8')).rows;

const hex = (s) => s.toLowerCase();

function decodeDelve(row) {
  const p = Buffer.from(row.payload, 'hex');
  return {
    dungeonId: p.readBigUInt64LE(0).toString(),
    delver: p.subarray(8, 24).toString('hex'),
    outcome: p[24],
    day: p.readUInt32LE(25),
  };
}

function decodeDeath(row) {
  const p = Buffer.from(row.payload, 'hex');
  return {
    tickFromPayload: p.length >= 8 ? Number(p.readBigUInt64LE(0)) : null,
    hunger: p.length >= 12 ? p.readUInt32LE(8) : null,
  };
}

const deathRows = deaths.map((row) => {
  const payload = decodeDeath(row);
  const matches = delves
    .map((delve) => ({ row: delve, decoded: decodeDelve(delve) }))
    .filter(
      ({ row: delve, decoded }) =>
        delve.tick === row.tick &&
        hex(decoded.delver) === hex(row.subject) &&
        decoded.outcome === 2,
    )
    .map(({ row: delve, decoded }) => ({
      sequence: delve.sequence,
      dungeonId: decoded.dungeonId,
      day: decoded.day,
      outcome: decoded.outcome,
    }));
  return {
    sequence: row.sequence,
    tick: row.tick,
    actor: row.actor,
    subject: row.subject,
    hunger: payload.hunger,
    payloadTick: payload.tickFromPayload,
    perishedDelves: matches,
  };
});

const actors = [...new Set(deathRows.map((row) => `${row.actor.tag}:${row.actor.id ?? ''}`))];
const allMatched = deathRows.every((row) => row.perishedDelves.length > 0);
console.log(
  JSON.stringify(
    {
      deaths: deathRows.length,
      actors,
      allMatchedToPerishedDelve: allMatched,
      rows: deathRows,
    },
    null,
    2,
  ),
);
