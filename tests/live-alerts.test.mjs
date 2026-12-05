// Testes do aviso de live (src/lib/liveAlerts.ts). Rode com `npm run test:live`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { firstInAWhile, startedLives } from '../src/lib/liveAlerts.ts';

const live = { streamId: 's' };

test('o que já estava no ar quando o canal aparece não é novidade', () => {
  const seen = new Map();
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live } } }), []);
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live } } }), []);
});

test('live nova num canal já conhecido é avisada uma vez, com canal, pessoa e tipo', () => {
  const seen = new Map();
  startedLives(seen, { comp: {}, treino: { bia: { screen: live } } });
  const now = { comp: { ana: { screen: live } }, treino: { bia: { screen: live, camera: live } } };
  assert.deepEqual(startedLives(seen, now), [
    { channelId: 'comp', uid: 'ana', kind: 'screen' },
    { channelId: 'treino', uid: 'bia', kind: 'camera' },
  ]);
  assert.deepEqual(startedLives(seen, now), []);
});

test('live que acaba e recomeça é novidade de novo', () => {
  const seen = new Map();
  startedLives(seen, { comp: { ana: { screen: live } } });
  assert.deepEqual(startedLives(seen, { comp: {} }), []);
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live } } }), [
    { channelId: 'comp', uid: 'ana', kind: 'screen' },
  ]);
});

test('canal cuja lista ainda não chegou, ou parou de chegar, recomeça do zero', () => {
  const seen = new Map();
  assert.deepEqual(startedLives(seen, { comp: undefined }), []);
  // A lista chega já com uma live: ela estava no ar antes, não começou agora.
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live } } }), []);
  // Acesso retirado e devolvido com outra live no ar: também não é novidade.
  startedLives(seen, { comp: undefined });
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live }, bia: { screen: live } } }), []);
});

test('canal que saiu da lista (outra categoria, sem acesso) é esquecido', () => {
  const seen = new Map();
  startedLives(seen, { comp: {} });
  startedLives(seen, {});
  assert.equal(seen.size, 0);
  // De volta à lista com uma live no ar: é o primeiro contato de novo.
  assert.deepEqual(startedLives(seen, { comp: { ana: { screen: live } } }), []);
});

test('uid com dois pontos não confunde o tipo da live', () => {
  const seen = new Map();
  startedLives(seen, { comp: {} });
  assert.deepEqual(startedLives(seen, { comp: { 'a:b': { camera: live } } }), [
    { channelId: 'comp', uid: 'a:b', kind: 'camera' },
  ]);
});

test('a mesma live avisada de novo em seguida conta uma vez só', () => {
  assert.equal(firstInAWhile('comp/ana:screen', 1_000_000), true);
  assert.equal(firstInAWhile('comp/ana:screen', 1_010_000), false);
  // A contagem recomeça a cada tentativa: só depois de 30 s de sossego avisa de novo.
  assert.equal(firstInAWhile('comp/ana:screen', 1_035_000), false);
  assert.equal(firstInAWhile('comp/ana:screen', 1_070_000), true);
  assert.equal(firstInAWhile('comp/bia:screen', 1_070_000), true);
});
