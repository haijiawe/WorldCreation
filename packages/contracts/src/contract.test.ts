/**
 * Frozen wire-contract guards for the generated TypeScript surface.
 *
 * The generator (`tools/dev/contracts-gen`) is the authority for what goes into
 * `src/generated/`; this file is the authority for what may NOT change there.
 * Every expectation below is a literal transcription of the Rust DTOs in
 * `crates/app-api/src/{dto.rs,error.rs}` — if one of these fails, the wire
 * contract changed and a human must decide whether that is allowed.
 *
 * These assertions deliberately read the *generated artifacts* (runtime values
 * plus the raw `bindings.ts` bytes), never the Rust source, so they still fail
 * if the generator itself starts emitting the wrong thing.
 */
import { Buffer } from "node:buffer";
import { readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";

import { describe, expect, it } from "vitest";

import {
  ERROR_CODES,
  ErrorCode,
  PROJECTION_VIEWS,
  ProjectionView,
  VIEW_MODES,
  ViewMode,
  type AiStatusDto,
  type AppInfoDto,
} from "./index";

/** `ErrorCode` wire values, exactly as frozen in `crates/app-api/src/error.rs`. */
const FROZEN_ERROR_CODES = [
  "INVALID_ARGUMENT",
  "PERMISSION_DENIED",
  "STALE_PROPOSAL",
  "MODEL_UNAVAILABLE",
  "BACKPRESSURE",
  "SNAPSHOT_CORRUPT",
  "STALE_REVISION",
  "SNAPSHOT_VERSION_UNSUPPORTED",
  "PROJECTION_PAYLOAD_TOO_LARGE",
  "INTERNAL",
] as const;

/** `AppInfoDto` field names, exactly as frozen in `crates/app-api/src/dto.rs`. */
const FROZEN_APP_INFO_FIELDS = [
  "app_version",
  "contract_version",
  "schema_version",
  "data_dir",
  "correlation_id",
  "view_mode",
] as const;

/**
 * `AiStatusDto` field names in declaration order, exactly as frozen in
 * `crates/app-api/src/ai.rs` (§4.7.1). These are the wire shape: renaming one is a
 * breaking change even though the Rust field is internal, because the UI decodes
 * literal keys.
 */
const FROZEN_AI_STATUS_FIELDS = [
  "enabled",
  "mode",
  "queued",
  "in_flight",
  "proposals_accepted",
  "proposals_rejected",
  "proposals_expired",
  "requests_dropped",
  "last_error",
  "model_id",
  "last_latency_ms",
] as const;

/** Every type the barrel is allowed to export — sorted, matching generator order. */
const FROZEN_EXPORTED_TYPES = [
  'AiStatusDto',
  'AmbianceRow',
  'AnchorRow',
  'ApiError',
  'AppInfoDto',
  'AppInfoRequest',
  'ArmyRow',
  'AscensionRow',
  'BattleRow',
  'BeingRow',
  'BirthRow',
  'BuildingRow',
  'CalendarFields',
  'CityRow',
  'CitySkyRow',
  'CivilWarRow',
  'CivilizationView',
  'ClinicRow',
  'ColonyRow',
  'ContactRow',
  'ContentPackArchiveReport',
  'ContentPackDetail',
  'ContentPackFile',
  'ContentPackFileContent',
  'ContentPackList',
  'ContentPackRejection',
  'ContentPackSummary',
  'ContentPackVerification',
  'CorruptionRow',
  'Coverage',
  'CreateContentPackRequest',
  'CreatedWorldReport',
  'CultureView',
  'DepositGoodRow',
  'DungeonRow',
  'EcologyView',
  'EconomyView',
  'EntityHistoryDto',
  'EntityHistoryRow',
  'EnvoyOutcomeRow',
  'EnvoyRow',
  'ErrorCode',
  'EventRow',
  'ExamRow',
  'ExpeditionRow',
  'ExplorationView',
  'ExportReport',
  'FactionalismRow',
  'FallRow',
  'FestivalRow',
  'FieldCropRow',
  'GeographyView',
  'GoodDefRow',
  'GoodRow',
  'HealthAgeBand',
  'HealthView',
  'HerdBreedRow',
  'HistoryRequest',
  'HouseholdSummary',
  'ImportReport',
  'IndustryView',
  'InventionRow',
  'JsonValue',
  'KindCoverage',
  'LayerView',
  'LocationMaterialRow',
  'LocationRow',
  'MandateRow',
  'MarketRow',
  'MarriageRow',
  'MaterialEntityRow',
  'MaterialView',
  'MilitaryView',
  'NextTechRow',
  'OfficeRow',
  'ParcelKindRow',
  'PeaceRow',
  'PoliticsView',
  'PowerRungRow',
  'ProjectionPage',
  'ProjectionRequest',
  'ProjectionRow',
  'ProjectionView',
  'PurseRow',
  'QuestCloseRow',
  'QuestRow',
  'RankRow',
  'RegionFlowRow',
  'RegionMaterialRow',
  'RegionRow',
  'RelationRow',
  'RemovalRow',
  'ReviewRow',
  'RouteRow',
  'SiegeRow',
  'SkyMoonRow',
  'SkyTermRow',
  'SkyViewDto',
  'SpeciesRow',
  'StageView',
  'StandingRow',
  'StateView',
  'StructureWorkRow',
  'SuccessionRow',
  'TechRow',
  'TreatyRow',
  'TrophicRow',
  'TurnRow',
  'VehicleWorkRow',
  'ViewMode',
  'WarRow',
  'WorkRow',
  'WorkshopRow',
  'WorldLayerViewDto',
  'WorldOverviewRow',
  'WorldStateViewDto',
  'WorldSummary',
] as const;

const BINDINGS_PATH = fileURLToPath(new URL("./generated/bindings.ts", import.meta.url));
const bindingsBytes = readFileSync(BINDINGS_PATH);
const bindingsText = bindingsBytes.toString("utf8");

/**
 * Compile-time half of the `AppInfoDto` guard: fails `tsc` (not just vitest) if
 * a field is added, removed or renamed, because the two key unions stop being
 * mutually assignable.
 */
type MutuallyAssignable<A extends PropertyKey, B extends PropertyKey> = [A] extends [B]
  ? [B] extends [A]
    ? true
    : false
  : false;

const appInfoFieldsMatchType: MutuallyAssignable<
  keyof AppInfoDto,
  (typeof FROZEN_APP_INFO_FIELDS)[number]
> = true;

/** Compile-time half of the `AiStatusDto` guard: same idea, §4.7.1 field list. */
const aiStatusFieldsMatchType: MutuallyAssignable<
  keyof AiStatusDto,
  (typeof FROZEN_AI_STATUS_FIELDS)[number]
> = true;

/**
 * Extracts the field names of a generated `export type X = { ... };` declaration.
 *
 * `[\s\S]` (not `.`) because a documented field puts its doc comment between the
 * braces: `AppInfoDto` happens to be emitted on one line, but `AiStatusDto` is not,
 * and a `.*?` body would silently fail to match there.
 */
function fieldNamesOf(typeName: string): string[] {
  const declaration = new RegExp(`^export type ${typeName} = \\{([\\s\\S]*?)\\};$`, "m");
  const match = declaration.exec(bindingsText);
  if (match === null) {
    throw new Error(`generated/bindings.ts is missing 'export type ${typeName}'`);
  }
  const body = match[1] ?? "";
  // Strip the per-field doc comments first: prose contains colons too (`on the tick
  // path: a timing reading ...`), and matching those would invent field names.
  const withoutDocs = body.replace(/\/\*\*[\s\S]*?\*\//g, "");
  return [...withoutDocs.matchAll(/([A-Za-z_][A-Za-z0-9_]*)\??\s*:/g)].map((m) => m[1] ?? "");
}

/**
 * Reads the declared type of the named fields of a generated object type.
 *
 * Unlike {@link fieldNamesOf} this spans newlines, because the documented
 * projection types carry doc comments between their fields. Doc-comment lines
 * start with `*`, `/` or nothing but asterisks, so anchoring on an identifier at
 * the start of a line cannot pick a type out of prose.
 */
function fieldTypesOf(typeName: string, fields: readonly string[]): string[] {
  const declaration = new RegExp(`^export type ${typeName} = \\{([\\s\\S]*?)\\};$`, "m");
  const match = declaration.exec(bindingsText);
  if (match === null) {
    throw new Error(`generated/bindings.ts is missing 'export type ${typeName}'`);
  }
  const body = match[1] ?? "";
  const declared = new Map<string, string>();
  for (const line of body.split("\n")) {
    const field = /^\s*([A-Za-z_][A-Za-z0-9_]*): (.+),\s*$/.exec(line);
    if (field !== null && field[1] !== undefined && field[2] !== undefined) {
      declared.set(field[1], field[2].trim());
    }
  }
  return fields.map((field) => {
    const type = declared.get(field);
    if (type === undefined) {
      throw new Error(`generated type ${typeName} has no field '${field}'`);
    }
    return type;
  });
}

describe("generated ErrorCode surface", () => {
  it("ERROR_CODES is exactly the ten frozen wire codes", () => {
    expect([...ERROR_CODES].sort()).toEqual([...FROZEN_ERROR_CODES].sort());
    expect(ERROR_CODES).toHaveLength(FROZEN_ERROR_CODES.length);
    expect(new Set(ERROR_CODES).size).toBe(FROZEN_ERROR_CODES.length);
  });

  it("ErrorCode const object maps exactly the frozen variants to wire values", () => {
    expect(ErrorCode).toEqual({
      InvalidArgument: "INVALID_ARGUMENT",
      PermissionDenied: "PERMISSION_DENIED",
      StaleProposal: "STALE_PROPOSAL",
      ModelUnavailable: "MODEL_UNAVAILABLE",
      Backpressure: "BACKPRESSURE",
      SnapshotCorrupt: "SNAPSHOT_CORRUPT",
      StaleRevision: "STALE_REVISION",
      SnapshotVersionUnsupported: "SNAPSHOT_VERSION_UNSUPPORTED",
      ProjectionPayloadTooLarge: "PROJECTION_PAYLOAD_TOO_LARGE",
      Internal: "INTERNAL",
    });
    // Both widgets must agree with each other, or the UI could match a value
    // that the type does not contain.
    expect(Object.values(ErrorCode).sort()).toEqual([...ERROR_CODES].sort());
  });

  it("freezes the wire strings byte-for-byte in the generated union", () => {
    // One assertion that fails on any renamed/removed/reordered variant, so this
    // guard cannot pass by matching a stale `.d.ts`-looking substring.
    const union = FROZEN_ERROR_CODES.map((code) => `"${code}"`).join(" | ");
    expect(bindingsText).toContain(`export type ErrorCode = ${union};`);
  });

  it("exports no error code that is not in the frozen set", () => {
    const frozen = new Set<string>(FROZEN_ERROR_CODES);
    for (const code of ERROR_CODES) {
      expect(frozen.has(code), `unexpected error code ${code}`).toBe(true);
    }
  });
});

/** Contract §5.3's closed view table, in declaration order. */
const FROZEN_PROJECTION_VIEWS = ["world_overview", "being_list", "event_feed"] as const;

describe("generated projection surface (contract §5.3)", () => {
  it("PROJECTION_VIEWS is exactly the three frozen view names", () => {
    expect([...PROJECTION_VIEWS]).toEqual([...FROZEN_PROJECTION_VIEWS]);
  });

  it("ProjectionView const object agrees with the union widget", () => {
    expect(ProjectionView).toEqual({
      WorldOverview: "world_overview",
      BeingList: "being_list",
      EventFeed: "event_feed",
    });
    expect(Object.values(ProjectionView).sort()).toEqual([...PROJECTION_VIEWS].sort());
  });

  it("freezes the view union byte-for-byte in the generated file", () => {
    const union = FROZEN_PROJECTION_VIEWS.map((view) => `"${view}"`).join(" | ");
    expect(bindingsText).toContain(`export type ProjectionView = ${union};`);
  });

  it("ProjectionRow is the union of the three row types", () => {
    expect(bindingsText).toContain(
      "export type ProjectionRow = WorldOverviewRow | BeingRow | EventRow;",
    );
  });

  /**
   * u64 crossing the wire as a JSON number silently loses precision above 2^53,
   * so §5.3 rule 3 types every u64 as a decimal string. This guards the generated
   * declarations: a `u64` that regresses to `number` fails here, not in the field.
   */
  it("types every u64 field as a string, never a number", () => {
    expect(fieldTypesOf("ProjectionPage", ["revision"])).toEqual(["string"]);
    expect(fieldTypesOf("WorldOverviewRow", ["tick", "revision"])).toEqual(["string", "string"]);
    expect(fieldTypesOf("EventRow", ["sequence", "tick"])).toEqual(["string", "string"]);
    expect(fieldTypesOf("WorldSummary", ["tick", "revision"])).toEqual(["string", "string"]);
  });

  it("keeps narrow counters as numbers so the UI can do arithmetic", () => {
    expect(fieldTypesOf("BeingRow", ["hunger_bp", "energy_bp"])).toEqual(["number", "number"]);
    expect(
      fieldTypesOf("WorldOverviewRow", ["being_count", "alive_count", "location_count"]),
    ).toEqual(["number", "number", "number"]);
  });

  it("types the R21/R22 birth ledger as a nullable nested row with numeric ages and household", () => {
    expect(fieldTypesOf("BeingRow", ["birth"])).toEqual(["BirthRow | null"]);
    expect(fieldTypesOf("BirthRow", ["birth_day", "age_days", "age_years"])).toEqual([
      "number",
      "number",
      "number",
    ]);
    expect(fieldTypesOf("BirthRow", ["household_id", "household_size"])).toEqual([
      "number",
      "number",
    ]);
    expect(fieldTypesOf("BirthRow", ["pillars", "element_counts"])).toEqual([
      "[string, string, string, string]",
      "[number, number, number, number, number]",
    ]);
  });

  it("declares next_cursor and projection_hash as explicitly nullable", () => {
    expect(fieldTypesOf("ProjectionPage", ["next_cursor", "projection_hash"])).toEqual([
      "string | null",
      "string | null",
    ]);
  });
});

describe("generated ContentPackFileContent shape (JOB-0113)", () => {
  it("has exactly the five frozen field names, in declaration order", () => {
    expect(fieldNamesOf("ContentPackFileContent")).toEqual([
      "pack_id",
      "path",
      "content",
      "bytes",
      "sha256",
    ]);
  });

  /**
   * 字节数与摘要是 u64 / 长度口径，走 JSON number 会在 2^53 之上静默丢精度，
   * 所以 §5.3 规则 3 要求它们以十进制字符串过线；content 是原文，必须留在 string。
   */
  it("把字节数与摘要钉成字符串，原文也保持字符串", () => {
    expect(fieldTypesOf("ContentPackFileContent", ["bytes", "sha256", "content"])).toEqual([
      "string",
      "string",
      "string",
    ]);
  });
});

describe("generated ViewMode surface", () => {
  it("ViewMode runtime object is exactly the two frozen modes", () => {
    expect(ViewMode).toEqual({ Studio: "studio", Headless: "headless" });
    expect(Object.keys(ViewMode).sort()).toEqual(["Headless", "Studio"]);
    expect(VIEW_MODES).toEqual(["studio", "headless"]);
  });
});

describe("generated AppInfoDto shape", () => {
  it("has exactly the six frozen field names, in declaration order", () => {
    expect(fieldNamesOf("AppInfoDto")).toEqual([...FROZEN_APP_INFO_FIELDS]);
  });

  it("agrees with the TypeScript type (compile-time guard)", () => {
    expect(appInfoFieldsMatchType).toBe(true);
  });

  it("keeps ApiError.details optional on the wire", () => {
    expect(bindingsText).toContain("details?: JsonValue | null");
  });
});

describe("generated AiStatusDto shape (contract §4.7.1)", () => {
  it("has exactly the eleven frozen field names, in declaration order", () => {
    expect(fieldNamesOf("AiStatusDto")).toEqual([...FROZEN_AI_STATUS_FIELDS]);
  });

  it("agrees with the TypeScript type (compile-time guard)", () => {
    expect(aiStatusFieldsMatchType).toBe(true);
  });

  /**
   * The reason this DTO is not just "another record": three fields are u64 lifetimes on
   * the Rust side, and a u64 rendered as a JSON number rounds at 2^53. §4.7.1 therefore
   * freezes them as decimal strings, and the UI decoder rejects a number outright.
   */
  it("types the four u64 counters as strings, never numbers", () => {
    expect(
      fieldTypesOf("AiStatusDto", [
        "proposals_accepted",
        "proposals_rejected",
        "proposals_expired",
        "requests_dropped",
      ]),
    ).toEqual(["string", "string", "string", "string"]);
  });

  it("keeps queued and in_flight as u32 numbers", () => {
    expect(fieldTypesOf("AiStatusDto", ["queued", "in_flight"])).toEqual(["number", "number"]);
  });

  it("keeps the three optional fields explicitly nullable, not optional", () => {
    expect(fieldNamesOf("AiStatusDto")).toEqual(
      expect.arrayContaining(["last_error", "model_id", "last_latency_ms"]),
    );
    expect(
      fieldTypesOf("AiStatusDto", ["last_error", "model_id", "last_latency_ms"]),
    ).toEqual(["string | null", "string | null", "number | null"]);
  });

  /**
   * `mode` is a `String` on the wire, not a TypeScript union: the closed set
   * (`disabled|no_model|ready|degraded|failing`) is enforced by `world_ai::status::AiMode`
   * and by the UI decoder, so a widened Rust enum does not silently become a TypeScript
   * type that the decoder can no longer match. `apps/studio/src/ai/modes.ts` is the
   * UI-side list, and `status.ts` narrows this `string` to it.
   */
  it("types mode as a plain string, not a generated union", () => {
    expect(fieldTypesOf("AiStatusDto", ["mode"])).toEqual(["string"]);
  });

  it("never exports AiPumpReport: §4.7 ruling B gives it no wire field", () => {
    expect(bindingsText).not.toContain("AiPumpReport");
  });
});

describe("generated artifact is reproducible text", () => {
  it("is UTF-8 without a BOM and uses LF line endings only", () => {
    expect(bindingsBytes.subarray(0, 3).equals(Buffer.from([0xef, 0xbb, 0xbf]))).toBe(false);
    expect(bindingsText).toBe(bindingsBytes.toString("utf8"));
    expect(bindingsText.includes("\r")).toBe(false);
    expect(bindingsText.endsWith("\n")).toBe(true);
  });

  it("contains no timestamp", () => {
    expect(bindingsText).not.toMatch(/\d{4}-\d{2}-\d{2}/);
    expect(bindingsText).not.toMatch(/\d{2}:\d{2}:\d{2}/);
  });

  it("contains no absolute or machine-specific path", () => {
    // Windows drive path (C:\... or C:/...), UNC share, or POSIX home/tmp path.
    expect(bindingsText).not.toMatch(/(?:^|[^A-Za-z0-9])[A-Za-z]:[\\/]/);
    expect(bindingsText).not.toMatch(/\\\\[A-Za-z0-9._-]+\\/);
    expect(bindingsText).not.toMatch(/(?:^|[\s"'`(])\/(?:Users|home|tmp|var|root)\//m);
    // The absolute path of this package must never leak into generated output.
    const packageDir = fileURLToPath(new URL("..", import.meta.url));
    expect(bindingsText.toLowerCase()).not.toContain(packageDir.toLowerCase().replace(/[\\/]$/, ""));
  });

  it("declares the frozen type set in sorted order", () => {
    const declared = [...bindingsText.matchAll(/^export type ([A-Za-z_][A-Za-z0-9_]*) =/gm)].map(
      (m) => m[1] ?? "",
    );
    expect(declared).toEqual([...FROZEN_EXPORTED_TYPES]);
    expect(declared).toEqual([...declared].sort());
  });

  it("carries the do-not-edit banner", () => {
    expect(bindingsText.startsWith("// Generated by contracts-gen")).toBe(true);
    expect(bindingsText).toContain("DO NOT EDIT");
  });
});
