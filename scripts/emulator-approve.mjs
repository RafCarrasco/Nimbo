// Somente para o emulador local: põe no servidor `nimbo` todas as contas que já entraram no app.
// A conta owner@nimbo.test vira a proprietária do servidor e a dona do Nimbo; as demais, membros.
// Uso: entre no app com ?devUser=owner (e outros nomes) e depois rode `npm run emulator:approve`.
// Emuladores em outras portas: FIREBASE_DATABASE_EMULATOR_HOST e FIREBASE_AUTH_EMULATOR_HOST.
const db = 'http://' + (process.env.FIREBASE_DATABASE_EMULATOR_HOST || '127.0.0.1:9000');
const auth = 'http://' + (process.env.FIREBASE_AUTH_EMULATOR_HOST || '127.0.0.1:9099');
const ns = '?ns=demo-nimbo-default-rtdb';
const headers = { Authorization: 'Bearer owner', 'Content-Type': 'application/json' };
const SERVER = 'nimbo';
const json = (url) => fetch(url, { headers }).then((res) => res.json());

// As contas vêm do emulador de login, não dos pedidos de entrada: enquanto o servidor não tem dono, as
// regras recusam o pedido (o servidor ainda "não existe").
const { users = [] } = await json(`${auth}/identitytoolkit.googleapis.com/v1/projects/demo-nimbo/accounts:batchGet`);
const approved = (await json(`${db}/servers/${SERVER}/approved.json${ns}`)) || {};
const now = Date.now();
const patch = {};
const added = [];
for (const { localId: uid, email = '' } of users) {
  if (approved[uid] === true) continue;
  const owner = email.startsWith('owner@');
  patch[`servers/${SERVER}/approved/${uid}`] = true;
  patch[`servers/${SERVER}/roles/${uid}`] = owner ? 'owner' : 'member';
  patch[`servers/${SERVER}/requests/${uid}`] = null;
  // A lista de servidores da conta e a prova de que ela é membro do Nimbo andam junto com a aprovação.
  patch[`userServers/${uid}/${SERVER}`] = now;
  // Membro do Nimbo: sem isso a conta fica na tela de espera (é o que um administrador do Nimbo aprova).
  patch[`platform/members/${uid}`] = true;
  patch[`platform/requests/${uid}`] = null;
  if (owner) {
    patch[`servers/${SERVER}/meta`] = { name: 'Nimbo', createdBy: uid, createdAt: now };
    // A lista que a dona do Nimbo vê (o nome fica nos dois lugares; renomear exige os dois).
    patch[`serverIndex/${SERVER}`] = { name: 'Nimbo', createdBy: uid, createdAt: now };
    patch[`platform/owner/${uid}`] = true;
  }
  added.push(email || uid);
}
if (!added.length) {
  console.log('Nenhuma conta nova no emulador. Entre no app com ?devUser=nome e rode de novo.');
} else {
  const res = await fetch(`${db}/.json${ns}`, { method: 'PATCH', headers, body: JSON.stringify(patch) });
  if (!res.ok) throw new Error(`O emulador recusou a gravação: ${res.status}`);
  console.log('Aprovados:', added.join(', '));
}
