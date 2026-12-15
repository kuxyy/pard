// CIE LCH <-> sRGB hex, following the CSS Color 4 definition of `lch()` (D50 white, Bradford
// adaptation). Theme recipes work on lightness, chroma and hue; themes are stored as hex.

/** Lightness 0-100, chroma 0 upward, hue in degrees. */
export type Lch = readonly [l: number, c: number, h: number];

type Vec = [number, number, number];
type Matrix = readonly [Vec, Vec, Vec];

const SRGB_TO_XYZ: Matrix = [
  [0.41239079926595934, 0.357584339383878, 0.1804807884018343],
  [0.21263900587151027, 0.715168678767756, 0.07219231536073371],
  [0.01933081871559182, 0.11919477979462598, 0.9505321522496607],
];
const XYZ_TO_SRGB: Matrix = [
  [3.2409699419045226, -1.537383177570094, -0.4986107602930034],
  [-0.9692436362808796, 1.8759675015077202, 0.04155505740717559],
  [0.05563007969699366, -0.20397695888897652, 1.0569715142428786],
];
const D65_TO_D50: Matrix = [
  [1.0479297925449969, 0.022946870601609652, -0.05019226628920524],
  [0.02962780877005599, 0.9904344267538799, -0.017073799063418826],
  [-0.009243040646204504, 0.015055191490298152, 0.7518742814281371],
];
const D50_TO_D65: Matrix = [
  [0.955473421488075, -0.02309845494876471, 0.06325924320057072],
  [-0.0283697093338637, 1.0099953980813041, 0.021041441191917323],
  [0.012314014864481998, -0.020507649298898964, 1.330365926242124],
];
const D50_WHITE: Vec = [0.3457 / 0.3585, 1, (1 - 0.3457 - 0.3585) / 0.3585];
const EPSILON = 216 / 24389;
const KAPPA = 24389 / 27;

function multiply(m: Matrix, [x, y, z]: Vec): Vec {
  return m.map((row) => row[0] * x + row[1] * y + row[2] * z) as Vec;
}

function channels(hex: string): Vec {
  return [1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16) / 255) as Vec;
}

function toHex(rgb: Vec): string {
  const byte = (v: number) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0");
  return `#${rgb.map(byte).join("")}`.toUpperCase();
}

export function hexToLch(hex: string): Lch {
  const linear = channels(hex).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)) as Vec;
  const xyz = multiply(D65_TO_D50, multiply(SRGB_TO_XYZ, linear));
  const [fx, fy, fz] = xyz.map((v, i) => {
    const t = v / (D50_WHITE[i] as number);
    return t > EPSILON ? Math.cbrt(t) : (KAPPA * t + 16) / 116;
  }) as Vec;
  const a = 500 * (fx - fy);
  const b = 200 * (fy - fz);
  const hue = (Math.atan2(b, a) * 180) / Math.PI;
  return [116 * fy - 16, Math.hypot(a, b), (hue + 360) % 360];
}

/** Gamma-encoded sRGB channels, possibly outside 0-1. */
function lchToRgb([l, c, h]: Lch): Vec {
  const a = c * Math.cos((h * Math.PI) / 180);
  const b = c * Math.sin((h * Math.PI) / 180);
  const fy = (l + 16) / 116;
  const fx = a / 500 + fy;
  const fz = fy - b / 200;
  const inverse = (f: number) => (f ** 3 > EPSILON ? f ** 3 : (116 * f - 16) / KAPPA);
  const y = l > KAPPA * EPSILON ? fy ** 3 : l / KAPPA;
  const xyz: Vec = [inverse(fx) * D50_WHITE[0], y * D50_WHITE[1], inverse(fz) * D50_WHITE[2]];
  return multiply(XYZ_TO_SRGB, multiply(D50_TO_D65, xyz)).map((v) =>
    Math.abs(v) <= 0.0031308 ? v * 12.92 : Math.sign(v) * (1.055 * Math.abs(v) ** (1 / 2.4) - 0.055),
  ) as Vec;
}

/** `#RRGGBB`. Lightness is clamped to 0-100; a color outside sRGB loses chroma, never hue. */
export function lchToHex([l, c, h]: Lch): string {
  const lightness = Math.min(100, Math.max(0, l));
  const chroma = Math.max(0, c);
  const inGamut = (value: number) => lchToRgb([lightness, value, h]).every((v) => v >= -0.0005 && v <= 1.0005);
  if (inGamut(chroma)) return toHex(lchToRgb([lightness, chroma, h]));
  let low = 0;
  let high = chroma;
  for (let step = 0; step < 20; step += 1) {
    const middle = (low + high) / 2;
    if (inGamut(middle)) low = middle;
    else high = middle;
  }
  return toHex(lchToRgb([lightness, low, h]));
}

/** The color nearest to `color` in lightness, keeping chroma and hue, that `accepts` takes. */
export function nearestLightness(color: Lch, accepts: (hex: string) => boolean): { hex: string; moved: number } | null {
  const [given, c, h] = color;
  // A lightness outside 0-100 would never step back into the range.
  const l = Math.min(100, Math.max(0, given));
  for (let moved = 0; moved <= 100; moved += 0.25) {
    for (const lightness of [l + moved, l - moved]) {
      if (lightness < 0 || lightness > 100) continue;
      const hex = lchToHex([lightness, c, h]);
      if (accepts(hex)) return { hex, moved };
    }
  }
  return null;
}

/** `a` moved `amount` (0-1) of the way to `b`, channel by channel in sRGB. */
export function mixHex(a: string, b: string, amount: number): string {
  const from = channels(a);
  const to = channels(b);
  return toHex(from.map((v, i) => v + ((to[i] as number) - v) * amount) as Vec);
}
