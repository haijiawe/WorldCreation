import fs from 'node:fs';

const page = JSON.parse(
  fs.readFileSync('jobs/r24-household-summary/beings-28.json', 'utf8'),
);
const rows = page.rows;
const withHousehold = rows.filter((row) => row.birth?.household);
const missing = rows.filter((row) => !row.birth || !row.birth.household);
const householdIds = new Set(
  rows.filter((row) => row.birth?.household_id).map((row) => row.birth.household_id),
);
const sizes = [...new Set(withHousehold.map((row) => row.birth.household.member_count))];
const headMatches = rows.filter(
  (row) => row.birth?.household?.head_id === row.being_id,
).length;
console.log({
  rows: rows.length,
  next_cursor: page.next_cursor,
  revision: page.revision,
});
console.log({
  withHousehold: withHousehold.length,
  missing: missing.length,
  householdIds: householdIds.size,
  memberCounts: sizes,
  headMatches,
});
console.log(
  JSON.stringify(
    rows.slice(0, 2).map((row) => ({
      being_id: row.being_id,
      name: row.name,
      birth: row.birth && {
        household_id: row.birth.household_id,
        household_size: row.birth.household_size,
        household: row.birth.household,
      },
    })),
    null,
    2,
  ),
);
console.log({ missingNames: missing.map((row) => row.name) });
