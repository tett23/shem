import { resolvePaperThickness } from "./paper.ts";

function equals(actual: unknown, expected: unknown): void {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `Expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`,
    );
  }
}

export function adr0110_i3_resolve_paper_thickness(): void {
  const estimated = resolvePaperThickness({
    grammageGsm: 80,
    bulkCm3PerG: 1.5,
  });
  equals(estimated, { micrometers: 120, source: "estimated-from-bulk" });
  const sameWeight = [120, 144].map((micrometers) =>
    resolvePaperThickness({
      grammageGsm: 80,
      thickness: { micrometers, source: "manufacturer" },
    })
  );
  equals(sameWeight, [
    { micrometers: 120, source: "manufacturer" },
    { micrometers: 144, source: "manufacturer" },
  ]);
  equals(resolvePaperThickness({ grammageGsm: 80 }), {
    micrometers: 80,
    source: "estimated-default-bulk",
  });
  equals(
    resolvePaperThickness({
      reamWeight: { kilograms: 40, widthMm: 500, heightMm: 1000 },
      bulkCm3PerG: 1.5,
    }),
    estimated,
  );
  equals(resolvePaperThickness({}), { micrometers: null, source: "unset" });
  const invalid = [
    { reamWeight: { kilograms: 40, widthMm: 0, heightMm: 1000 } },
    { reamWeight: { kilograms: 40, widthMm: NaN, heightMm: 1000 } },
    { grammageGsm: 0 },
    { bulkCm3PerG: -1 },
    { grammageGsm: Number.MAX_VALUE, bulkCm3PerG: 2 },
    { thickness: { micrometers: Infinity, source: "measured" as const } },
  ];
  for (const stock of invalid) {
    let rejected = false;
    try {
      resolvePaperThickness(stock);
    } catch (error) {
      rejected = error instanceof RangeError;
    }
    if (!rejected) {
      throw new Error(`Expected rejection for ${JSON.stringify(stock)}`);
    }
  }
}

Deno.test(adr0110_i3_resolve_paper_thickness);
