/** Positive CIE XYZ components, relative to D50 with Y = 1 for the PCS white. */
export type PaperColorXyz = readonly [number, number, number];

export type PaperStock = Readonly<{
  name?: string;
  outputIcc?: Uint8Array;
  colorXyzD50?: PaperColorXyz;
  grammageGsm?: number;
  bulkCm3PerG?: number;
  thickness?: Readonly<{
    micrometers: number;
    source: "measured" | "manufacturer";
  }>;
  reamWeight?: Readonly<{
    /** Kilograms per 1,000 sheets of the given parent size. */
    kilograms: number;
    widthMm: number;
    heightMm: number;
  }>;
}>;

export type PaperThickness =
  | Readonly<{
    micrometers: number;
    source:
      | "measured"
      | "manufacturer"
      | "estimated-from-bulk"
      | "estimated-default-bulk";
  }>
  | Readonly<{ micrometers: null; source: "unset" }>;

function positive(value: number, field: string): number {
  if (!Number.isFinite(value) || value <= 0) {
    throw new RangeError(`${field} must be finite and positive.`);
  }
  return value;
}

/** Resolves preview thickness without applying any manufacturing tolerances. */
export function resolvePaperThickness(stock?: PaperStock): PaperThickness {
  const { thickness, reamWeight, bulkCm3PerG, grammageGsm } = stock ?? {};
  const bulk = bulkCm3PerG === undefined
    ? undefined
    : positive(bulkCm3PerG, "Paper bulk");
  let reamGrammage: number | undefined;
  if (reamWeight) {
    const kg = positive(reamWeight.kilograms, "Ream weight");
    const width = positive(reamWeight.widthMm, "Parent sheet width");
    const height = positive(reamWeight.heightMm, "Parent sheet height");
    reamGrammage = positive(
      kg / ((width / 1_000) * (height / 1_000)),
      "Calculated grammage",
    );
  }
  const grammage = grammageGsm === undefined
    ? reamGrammage
    : positive(grammageGsm, "Paper grammage");
  if (thickness) {
    return {
      micrometers: positive(thickness.micrometers, "Sheet thickness"),
      source: thickness.source,
    };
  }
  if (grammage === undefined) return { micrometers: null, source: "unset" };
  return {
    micrometers: positive(grammage * (bulk ?? 1), "Estimated sheet thickness"),
    source: bulk === undefined
      ? "estimated-default-bulk"
      : "estimated-from-bulk",
  };
}
