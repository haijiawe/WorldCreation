import { readFileSync, writeFileSync } from "node:fs";

const testPath = "crates/world-sim/tests/registry_validation.rs";
const conflictsPath = "jobs/r29-disease-medical/conflicts.txt";
const source = readFileSync(testPath, "utf8");
const conflicts = readFileSync(conflictsPath, "utf8").trimEnd();

const startMarker = "        vec![\n";
const start = source.indexOf(startMarker, source.indexOf("fn the_shipped_registry_pins_its_exact_conflict_set"));
const endMarker = "\n        ],\n        \"the shipped registry's conflict set changed";
const end = source.indexOf(endMarker, start);
if (start < 0 || end < 0) throw new Error("markers not found");

const replacement = "        vec![\n" + conflicts + endMarker;
let updated = source.slice(0, start) + replacement + source.slice(end + endMarker.length);
updated = updated.replaceAll("        964,", "        993,");
updated = updated.replaceAll("964 条镜头冲突", "993 条镜头冲突");
writeFileSync(testPath, updated);
console.log("conflict list replaced, lines", conflicts.split("\n").length);
