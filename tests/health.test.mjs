// Testes da linha de "saúde do motor" (src/live/health.ts). Rode com `npm run test:live`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { healthLine } from '../src/live/health.ts';

test('a linha diz codificador, resolução, taxa pedida, produzida e quantos assistem', () => {
  assert.equal(
    healthLine({ encoder: 'NVIDIA H.264 Encoder MFT 640x360', targetBitrate: 800_000, producedBitrate: 320_000, viewers: 3 }),
    'NVIDIA H.264 Encoder MFT 640x360 | alvo 0.8 Mbps | produzido 0.3 | espectadores 3',
  );
});

test('do app 0.5.9 em diante entra o que limita a taxa', () => {
  const line = healthLine({
    encoder: 'NVIDIA H.264 Encoder MFT 1920x1080',
    targetBitrate: 2_400_000,
    producedBitrate: 2_300_000,
    viewers: 4,
    lowestEstimate: 2_900_000,
    lossLimit: 2_400_000,
  });
  assert.equal(line, 'NVIDIA H.264 Encoder MFT 1920x1080 | alvo 2.4 Mbps | produzido 2.3 | espectadores 4 | menor banda 2.9 | freio por perda 2.4');
});

test('sem codificador (captura ainda subindo) não há linha, e ela nunca passa do que a regra do banco aceita', () => {
  assert.equal(healthLine({ viewers: 0 }), '');
  assert.ok(healthLine({ encoder: 'x'.repeat(500), targetBitrate: 1, producedBitrate: 1, viewers: 1, lowestEstimate: 1, lossLimit: 1 }).length <= 200);
});
