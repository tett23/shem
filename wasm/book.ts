import { type PaperStock, resolvePaperThickness } from "./paper.ts";

export type Binding = "left" | "right";
export type PageBoxSource = "TrimBox" | "CropBox" | "MediaBox";
type Rect = Readonly<{ x: number; y: number; width: number; height: number }>;
type SizeMm = Readonly<{ width: number; height: number }>;

export type BookPageGeometry = Readonly<{
  pdfSha256: string;
  page: number;
  width: number;
  height: number;
  /** Selected [left, bottom, right, top], as signed decimal Q32.32 integers. */
  box: readonly [string, string, string, string];
  boxSource: PageBoxSource;
  /** Signed decimal Q32.32 integer, with 1 pt equal to 2^32. */
  userUnit: string;
  dpi: number;
  rotate: 0 | 90 | 180 | 270;
  matrix: readonly [string, string, string, string, string, string];
}>;

export type BookPageFrame = Readonly<{
  widthMm: number;
  heightMm: number;
  boxSource: PageBoxSource;
  /** True trimmed rectangle in the raster before rounding its size up. */
  image: Rect;
}>;

export type BookLayoutInput = Readonly<{
  pages: readonly BookPageGeometry[];
  cover?: BookPageGeometry;
  bodyPaper?: PaperStock;
  coverPaper?: PaperStock;
  binding: Binding;
  spineMm?: number;
  gutterMm?: Readonly<{ left?: number; right?: number }>;
  openingDegrees?: number;
}>;

export type SpreadPage = Readonly<{
  index: number;
  page: number | null;
  blank: boolean;
  gutterEdge: Binding;
  gutterMm: number | undefined;
}>;
type Spread = Readonly<{ left: SpreadPage | null; right: SpreadPage | null }>;

export type CoverPanel = Readonly<{
  role: "front" | "spine" | "back";
  xMm: number;
  widthMm: number;
}>;

const fixedScale = 2 ** 32;
const mmPerPoint = 25.4 / 72;

function requirePositive(n: number, field: string): number {
  if (!Number.isFinite(n) || n <= 0) {
    throw new RangeError(`${field} must be finite and positive.`);
  }
  return n;
}

function requireRange(n: number, max: number, field: string): number {
  if (!Number.isFinite(n) || n < 0 || n > max) {
    throw new RangeError(`${field} must be between 0 and ${max}.`);
  }
  return n;
}

function raw(input: string): bigint {
  if (!/^-?\d{1,19}$/.test(input)) {
    throw new TypeError("Invalid geometry-v1 coefficient.");
  }
  const value = BigInt(input);
  if (BigInt.asIntN(64, value) !== value) {
    throw new RangeError("Geometry-v1 coefficient exceeds Q32.32.");
  }
  return value;
}

export function pageFrame(page: BookPageGeometry): BookPageFrame {
  const [left, bottom, right, top] = page.box.map(raw);
  const unit = Number(raw(page.userUnit)) / fixedScale;
  requirePositive(unit, "UserUnit");
  const mmPerRaw = unit * mmPerPoint / fixedScale;
  const w = requirePositive(Number(right - left) * mmPerRaw, "Page width");
  const h = requirePositive(Number(top - bottom) * mmPerRaw, "Page height");
  if (
    ![page.width, page.height, page.page, page.dpi].every((n) =>
      Number.isSafeInteger(n) && n > 0
    ) || ![0, 90, 180, 270].includes(page.rotate) ||
    !["TrimBox", "CropBox", "MediaBox"].includes(page.boxSource)
  ) {
    throw new RangeError("Invalid page geometry-v1 dimensions or box source.");
  }

  const [a, b, c, d, e, f] = page.matrix.map(raw);
  if (a * d - b * c === 0n) {
    throw new RangeError("Singular geometry-v1 page transform.");
  }
  const px = (x: bigint, y: bigint, m: bigint, n: bigint, t: bigint) =>
    Number(m * x + n * y + (t << 32n)) / (fixedScale * fixedScale);
  const corners = [[left, bottom], [left, top], [right, bottom], [right, top]];
  const xs = corners.map(([x, y]) => px(x, y, a, c, e));
  const ys = corners.map(([x, y]) => px(x, y, b, d, f));
  const x = Math.max(0, Math.min(...xs));
  const y = Math.max(0, Math.min(...ys));
  const image = {
    x,
    y,
    width: requirePositive(
      Math.min(page.width, Math.max(...xs)) - x,
      "Transformed page width",
    ),
    height: requirePositive(
      Math.min(page.height, Math.max(...ys)) - y,
      "Transformed page height",
    ),
  };
  const turn = page.rotate === 90 || page.rotate === 270;
  return {
    widthMm: turn ? h : w,
    heightMm: turn ? w : h,
    boxSource: page.boxSource,
    image,
  };
}

export function layoutBookPreview(input: BookLayoutInput) {
  if (input.pages.length === 0) {
    throw new RangeError("Supply at least one body page.");
  }
  if (input.binding !== "left" && input.binding !== "right") {
    throw new RangeError("Binding must be left or right.");
  }
  const frames = input.pages.map(pageFrame);
  const { widthMm, heightMm } = frames[0];
  // The same physical dimensions can result from different PDF boxes and
  // UserUnit values. Allow for the coordinate representation's rounding.
  const same = (a: number, b: number) => Math.abs(a - b) <= 1e-7;
  frames.forEach((frame, index) => {
    if (!same(frame.widthMm, widthMm) || !same(frame.heightMm, heightMm)) {
      throw new RangeError(
        `Body page ${input.pages[index].page} has different trim dimensions.`,
      );
    }
  });
  const openingDegrees = requireRange(
    input.openingDegrees ?? 110,
    180,
    "Opening angle",
  );
  const gutter = (n: number | undefined, field: string) =>
    n === undefined
      ? undefined
      : requireRange(same(n, widthMm) ? widthMm : n, widthMm, field);
  const gutters = {
    left: gutter(input.gutterMm?.left, "The left gutter"),
    right: gutter(input.gutterMm?.right, "The right gutter"),
  };
  const bodyPaperThickness = resolvePaperThickness(input.bodyPaper);
  const coverPaperThickness = resolvePaperThickness(input.coverPaper);
  const leaves = Math.ceil(input.pages.length / 2);
  const bodyThicknessMm = bodyPaperThickness.micrometers === null
    ? null
    : requirePositive(
      leaves * bodyPaperThickness.micrometers / 1000,
      "Body thickness",
    );
  const coverThicknessMm = coverPaperThickness.micrometers === null
    ? null
    : coverPaperThickness.micrometers / 1000;
  const spineMm = input.spineMm === undefined
    ? bodyThicknessMm
    : requirePositive(input.spineMm, "Spine width");
  const spineSource = input.spineMm !== undefined
    ? "specified" as const
    : bodyThicknessMm === null
    ? "unset" as const
    : "body" as const;

  const spreadPage = (
    index: number | null,
    side: Binding,
  ): SpreadPage | null => {
    if (index === null || index >= 2 * leaves) return null;
    return {
      index,
      page: input.pages[index]?.page ?? null,
      blank: index >= input.pages.length,
      gutterEdge: side === "left" ? "right" : "left",
      gutterMm: gutters[side],
    };
  };
  const spread = (left: number | null, right: number | null): Spread =>
    input.binding === "left"
      ? { left: spreadPage(left, "left"), right: spreadPage(right, "right") }
      : { left: spreadPage(right, "left"), right: spreadPage(left, "right") };
  const spreads = [spread(null, 0)];
  for (let i = 1; i < 2 * leaves; i += 2) spreads.push(spread(i, i + 1));

  const coverFrame = input.cover ? pageFrame(input.cover) : undefined;
  const coverPanels: CoverPanel[] | null = spineMm === null ? null : [
    { role: input.binding === "left" ? "back" : "front", xMm: 0, widthMm },
    { role: "spine", xMm: widthMm, widthMm: spineMm },
    {
      role: input.binding === "left" ? "front" : "back",
      xMm: widthMm + spineMm,
      widthMm,
    },
  ];
  const coverWidthMm = spineMm === null
    ? null
    : requirePositive(2 * widthMm + spineMm, "Expanded cover width");
  const coverArtwork = coverFrame
    ? {
      xMm: ((coverWidthMm ?? coverFrame.widthMm) - coverFrame.widthMm) / 2,
      yMm: (heightMm - coverFrame.heightMm) / 2,
      widthMm: coverFrame.widthMm,
      heightMm: coverFrame.heightMm,
      scale: 1 as const,
    }
    : undefined;
  const coverDifferenceMm: SizeMm | undefined =
    coverFrame && coverWidthMm !== null
      ? {
        width: same(coverFrame.widthMm, coverWidthMm)
          ? 0
          : coverFrame.widthMm - coverWidthMm,
        height: same(coverFrame.heightMm, heightMm)
          ? 0
          : coverFrame.heightMm - heightMm,
      }
      : undefined;
  return {
    widthMm,
    heightMm,
    frames,
    openingDegrees,
    leaves,
    spreads,
    spineMm,
    spineSource,
    bodyThicknessMm,
    bodyThicknessSource: bodyPaperThickness.source,
    coverThicknessMm,
    coverThicknessSource: coverPaperThickness.source,
    coverWidthMm,
    coverFrame,
    coverPanels,
    coverArtwork,
    coverDifferenceMm,
  };
}

export type BookLayout = ReturnType<typeof layoutBookPreview>;
