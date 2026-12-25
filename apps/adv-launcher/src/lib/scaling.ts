export type Scale = "fit" | "int";
export type GameScale = Scale | "stretch" | "custom";

export function normalizeGlobalScale(value: unknown): Scale {
  return value === "int" ? "int" : "fit";
}

export function normalizeGameScale(value: unknown): GameScale | undefined {
  switch (value) {
    case "fill":
    case "auto":
      return "fit";
    case "fit":
    case "int":
    case "stretch":
    case "custom":
      return value;
    default:
      return undefined;
  }
}
