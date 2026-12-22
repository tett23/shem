// node split_cpuprofile.mjs <file.cpuprofile>
// Splits the samples inside proof_prepare by the function that the image loader called.
import { readFileSync } from "node:fs";
const { nodes, samples } = JSON.parse(readFileSync(process.argv[2], "utf8"));
const byId = new Map(nodes.map((n) => [n.id, n]));
const parent = new Map(nodes.flatMap((n) => (n.children ?? []).map((c) => [c, n.id])));
// The names from the leaf to the frame below the root.
const path = (id) => {
  const names = [];
  for (; parent.has(id); id = parent.get(id)) names.push(byId.get(id).callFrame.functionName);
  return names;
};
const hits = new Map();
for (const id of samples) hits.set(id, (hits.get(id) ?? 0) + 1);
const inLoad = new Map(), inPrepare = new Map(), outside = new Map();
const add = (map, key, n) => map.set(key, (map.get(key) ?? 0) + n);
let total = 0;
for (const [id, n] of hits) {
  const names = path(id);
  const prepare = names.findIndex((x) => x.includes("proof_prepare"));
  if (prepare < 0) {
    add(outside, names.at(-1) ?? "(root)", n);
    continue;
  }
  total += n;
  const load = names.findLastIndex((x) => x.includes("ContoneImage") && x.includes("load"));
  if (load < 0) add(inPrepare, names[0], n);
  else add(inLoad, load > 0 ? names[load - 1] : "(self)", n);
}
console.log(`samples in proof_prepare: ${total}, in all: ${samples.length}`);
for (const [title, map] of [["called by the image loader", inLoad], ["leaves elsewhere in proof_prepare", inPrepare], ["outside proof_prepare", outside]]) {
  console.log(title);
  for (const [name, n] of [...map].sort((a, b) => b[1] - a[1]).slice(0, 12)) {
    console.log(`  ${(n / total * 100).toFixed(2).padStart(6)}% ${n} ${name.slice(0, 110)}`);
  }
}
