/** Extracts API prices from LiteLLM's model list (scripts/prices.mjs), for the test that pins it. */
export interface Rates {
  input?: number;
  output?: number;
  cache_read?: number;
  cache_write?: number;
  cache_write_1h?: number;
}

export interface Above extends Rates {
  tokens: number;
  priority?: Rates;
  ultrafast?: Rates;
}

export interface PriceEntry extends Rates {
  search?: number;
  above?: Above;
  priority?: Rates;
  ultrafast?: Rates;
  context?: number;
  fast?: number;
}

export function entry(name: string, m: Record<string, unknown>): PriceEntry | null;
export function prices(
  list: Record<string, Record<string, unknown>>,
  asOf: string,
): { source: string; as_of: string; per: string; models: Record<string, PriceEntry> };
