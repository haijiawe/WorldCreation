// R50 真实入口证据：内容包格式、迁移、能力与严格编译都走 `worldctl content`。
//
// 造三个包（都不进仓库）：
//   .tmp/r50-pack-v1        内置包副本，删掉 format_version 与 capabilities（= R50 之前的包）
//   .tmp/r50-pack-conflict  v1 副本，rules/material.json 写一个与 harsh 不同的值
//   .tmp/r50-pack-nocap     内置包副本，capabilities 只给 content
//
// 所有输出写到 jobs/r50-mod-sandbox/，文件名即证据名。

import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";

const repo = process.cwd();
const out = join(repo, "jobs", "r50-mod-sandbox");
const tmp = join(repo, ".tmp");
const worldctl = join(repo, "target", "release", "worldctl.exe");
const bin = existsSync(worldctl) ? worldctl : join(repo, "target", "debug", "worldctl.exe");

/** 跑一条 worldctl，返回 { exit, stdout, stderr }；非零不抛。 */
function run(args) {
  try {
    const stdout = execFileSync(bin, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
    return { exit: 0, stdout: stdout.trim(), stderr: "" };
  } catch (error) {
    return {
      exit: error.status ?? -1,
      stdout: (error.stdout ?? "").toString().trim(),
      stderr: (error.stderr ?? "").toString().trim(),
    };
  }
}

/** 把一次调用写成 JSON 证据文件。 */
function record(name, result) {
  const payload = { exit: result.exit, stdout: result.stdout, stderr: result.stderr };
  writeFileSync(join(out, name), JSON.stringify(payload, null, 2) + "\n", "utf8");
  console.log(`${name}: exit=${result.exit}`);
  return payload;
}

/** 按仓库约定重排 manifest：key 排序、2 空格缩进、末尾换行。 */
function rewriteManifest(dir, edit) {
  const path = join(dir, "manifest.json");
  const object = JSON.parse(readFileSync(path, "utf8"));
  edit(object);
  const sorted = Object.fromEntries(Object.keys(object).sort().map((key) => [key, object[key]]));
  writeFileSync(path, JSON.stringify(sorted, null, 2) + "\n", "utf8");
}

/** 手写递归复制：Windows 上 `cpSync` 在这台机器会 abort，不值得为 18 个文件趟那趟坑。 */
function copyDir(from, to) {
  mkdirSync(to, { recursive: true });
  for (const entry of readdirSync(from, { withFileTypes: true })) {
    const source = join(from, entry.name);
    const target = join(to, entry.name);
    if (entry.isDirectory()) copyDir(source, target);
    else if (entry.isFile()) copyFileSync(source, target);
  }
}

/** 复制内置包到 .tmp 下的一个新目录。 */
function copyBuiltin(name) {
  const dest = join(tmp, name);
  if (existsSync(dest)) rmSync(dest, { recursive: true, force: true });
  copyDir(join(repo, "assets", "content"), dest);
  return dest;
}

if (!existsSync(out)) mkdirSync(out, { recursive: true });
if (!existsSync(tmp)) mkdirSync(tmp, { recursive: true });

// 1. 内置包：格式 2、能力 content+rules、不需要迁移。
record("01-builtin-inspect.json", run(["content", "--action", "inspect", "--pack-dir", join(repo, "assets", "content")]));
record("02-builtin-rules.json", run(["content", "--action", "rules", "--pack-dir", join(repo, "assets", "content")]));

// 2. R50 之前的包：没有 format_version / capabilities。
const v1 = copyBuiltin("r50-pack-v1");
rewriteManifest(v1, (object) => {
  delete object.format_version;
  delete object.capabilities;
});
record("03-v1-inspect.json", run(["content", "--action", "inspect", "--pack-dir", v1]));

// 3. 迁移到 --out，再对结果做一次幂等迁移。
const v1out = join(tmp, "r50-pack-v1-out");
rmSync(v1out, { recursive: true, force: true });
record("04-v1-migrate.json", run(["content", "--action", "migrate", "--pack-dir", v1, "--out", v1out]));
record("05-v1-migrated-inspect.json", run(["content", "--action", "inspect", "--pack-dir", v1out]));
const again = join(tmp, "r50-pack-v1-out2");
rmSync(again, { recursive: true, force: true });
record("06-v1-migrate-again.json", run(["content", "--action", "migrate", "--pack-dir", v1out, "--out", again]));

// 4. 迁移不改内容身份：`content_hash` 与每个登记文件的摘要都必须是原值。
//    manifest 字节本身会变——迁移按 key 排序重写，`files` 元素里的键序也随之统一，
//    这是 `serde_json::Map` 的有序序列化，不是内容变化。
const builtinManifest = JSON.parse(readFileSync(join(repo, "assets", "content", "manifest.json"), "utf8"));
const migratedManifest = JSON.parse(readFileSync(join(v1out, "manifest.json"), "utf8"));
const byPath = (manifest) =>
  [...manifest.files].sort((a, b) => a.path.localeCompare(b.path)).map((file) => [file.path, file.sha256, file.bytes]);
const listingEqual = JSON.stringify(byPath(builtinManifest)) === JSON.stringify(byPath(migratedManifest));
writeFileSync(
  join(out, "07-manifest-equivalence.json"),
  JSON.stringify(
    {
      builtin_bytes: readFileSync(join(repo, "assets", "content", "manifest.json")).length,
      migrated_bytes: readFileSync(join(v1out, "manifest.json")).length,
      bytes_identical: readFileSync(join(repo, "assets", "content", "manifest.json")).equals(
        readFileSync(join(v1out, "manifest.json")),
      ),
      content_hash_builtin: builtinManifest.content_hash,
      content_hash_migrated: migratedManifest.content_hash,
      dataset_version_builtin: builtinManifest.dataset_version,
      dataset_version_migrated: migratedManifest.dataset_version,
      listed_files_identical: listingEqual,
      listed_files: builtinManifest.files.length,
    },
    null,
    2,
  ) + "\n",
  "utf8",
);
console.log(`07-manifest-equivalence.json: listed_files_identical=${listingEqual}`);

// 5. 冲突包：material 写 hunger_per_tick_bp，harsh 也写了且值不同 → 严格编译必须失败。
//    内置包的 material.json 没有 `rules` 段，这里补一个嵌套段（这就是规则覆盖的写法）。
const conflict = copyBuiltin("r50-pack-conflict");
const materialPath = join(conflict, "rules", "material.json");
const material = JSON.parse(readFileSync(materialPath, "utf8"));
material.rules = { ...(material.rules ?? {}), hunger_per_tick_bp: 4321 };
writeFileSync(materialPath, JSON.stringify(material, null, 2) + "\n", "utf8");
record("08-conflict-rules.json", run(["content", "--action", "rules", "--pack-dir", conflict]));
record("09-conflict-inspect.json", run(["content", "--action", "inspect", "--pack-dir", conflict]));

// 6. 能力拒绝：声明了规则却只给 content 能力。
const nocap = copyBuiltin("r50-pack-nocap");
rewriteManifest(nocap, (object) => {
  object.capabilities = ["content"];
});
record("10-nocap-inspect.json", run(["content", "--action", "inspect", "--pack-dir", nocap]));

// 7. 未知能力必须被拒绝（manifest 里写一个不认识的词）。
const unknown = copyBuiltin("r50-pack-unknown-cap");
rewriteManifest(unknown, (object) => {
  object.capabilities = ["content", "sandbox"];
});
record("11-unknown-capability-inspect.json", run(["content", "--action", "inspect", "--pack-dir", unknown]));
