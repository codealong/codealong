// What scripts/prices.mjs takes from LiteLLM's list: standard, long-prompt, priority and
// ultrafast rates, skipping models without an ultrafast tier.
import { expect, test } from 'vitest';
import { entry, prices } from '../scripts/prices.mjs';

test('extracts ultrafast rates beside priority, under and over the long-prompt line', () => {
  const got = entry('gpt-6.2-astra', {
    litellm_provider: 'openai',
    mode: 'chat',
    max_input_tokens: 922_000,
    input_cost_per_token: 8e-6,
    output_cost_per_token: 40e-6,
    cache_read_input_token_cost: 0.4e-6,
    cache_creation_input_token_cost: 10e-6,
    input_cost_per_token_priority: 16e-6,
    output_cost_per_token_priority: 80e-6,
    cache_read_input_token_cost_priority: 0.8e-6,
    cache_creation_input_token_cost_priority: 20e-6,
    input_cost_per_token_ultrafast: 24e-6,
    output_cost_per_token_ultrafast: 120e-6,
    cache_read_input_token_cost_ultrafast: 1.2e-6,
    cache_creation_input_token_cost_ultrafast: 30e-6,
    input_cost_per_token_above_272k_tokens: 16e-6,
    output_cost_per_token_above_272k_tokens: 60e-6,
    cache_read_input_token_cost_above_272k_tokens: 0.8e-6,
    cache_creation_input_token_cost_above_272k_tokens: 20e-6,
    input_cost_per_token_above_272k_tokens_priority: 32e-6,
    output_cost_per_token_above_272k_tokens_priority: 120e-6,
    cache_read_input_token_cost_above_272k_tokens_priority: 1.6e-6,
    cache_creation_input_token_cost_above_272k_tokens_priority: 40e-6,
    input_cost_per_token_above_272k_tokens_ultrafast: 48e-6,
    output_cost_per_token_above_272k_tokens_ultrafast: 180e-6,
    cache_read_input_token_cost_above_272k_tokens_ultrafast: 2.4e-6,
    cache_creation_input_token_cost_above_272k_tokens_ultrafast: 60e-6,
  });

  expect(got).toEqual({
    input: 8,
    output: 40,
    cache_read: 0.4,
    cache_write: 10,
    priority: { input: 16, output: 80, cache_read: 0.8, cache_write: 20 },
    ultrafast: { input: 24, output: 120, cache_read: 1.2, cache_write: 30 },
    above: {
      tokens: 272_000,
      input: 16,
      output: 60,
      cache_read: 0.8,
      cache_write: 20,
      priority: { input: 32, output: 120, cache_read: 1.6, cache_write: 40 },
      ultrafast: { input: 48, output: 180, cache_read: 2.4, cache_write: 60 },
    },
    context: 922_000,
  });
});

test('omits ultrafast for models that have no ultrafast rates', () => {
  const list = {
    'gpt-6.3-astra': {
      litellm_provider: 'openai',
      mode: 'chat',
      input_cost_per_token: 8e-6,
      output_cost_per_token: 40e-6,
      input_cost_per_token_priority: 16e-6,
      output_cost_per_token_priority: 80e-6,
      input_cost_per_token_above_272k_tokens: 16e-6,
      output_cost_per_token_above_272k_tokens: 60e-6,
      input_cost_per_token_above_272k_tokens_priority: 32e-6,
      output_cost_per_token_above_272k_tokens_priority: 120e-6,
    },
  };
  const out = prices(list, '2026-12-19');
  expect(out.models['gpt-6.3-astra'].ultrafast).toBeUndefined();
  expect(out.models['gpt-6.3-astra'].above?.ultrafast).toBeUndefined();
});
