// Onde cada coisa mora no banco. São três famílias de caminhos:
//   servidor    categorias, canais, cargos, membros, convites e as salas de live de uma comunidade;
//   conta       perfil, foto, presença e preferências de cada pessoa (valem no Nimbo inteiro);
//   plataforma  o servidor de retransmissão (TURN) e quem cuida dele.
// Cada servidor tem o próprio nó, `servers/{id}/...`, com as salas dentro (`servers/{id}/rooms`). Todo o
// código monta os caminhos por aqui. As regras do banco (scripts/build-rules.mjs) seguem o mesmo desenho.

/** Um servidor (comunidade) e onde ficam os dados dele. */
export type Server = {
  readonly id: string;
  /** Raiz dos dados do servidor: `${root}/channels`, `${root}/roles/{uid}`... */
  readonly root: string;
  /** Raiz das salas de live: `${rooms}/{canal}/members`... */
  readonly rooms: string;
};

/** O servidor que já existia antes de haver servidores: a comunidade do Nimbo. */
export const MAIN_SERVER = 'nimbo';

const known = new Map<string, Server>();
/** O servidor de um id. O mesmo id devolve sempre o mesmo objeto (serve de dependência em efeitos). */
export function serverOf(id: string): Server {
  let server = known.get(id);
  if (!server) known.set(id, (server = { id, root: `servers/${id}`, rooms: `servers/${id}/rooms` }));
  return server;
}

/** Caminho de um dado da conta: `profiles/{uid}`, `avatars/{uid}`, `presence/{uid}`, `prefs/{uid}`. */
export const accountPath = (sub: string) => sub;
/** Caminho de um dado da plataforma: `turn`, `turnUsage/{mês}`, `netAdmins/{uid}`. */
export const platformPath = (sub: string) => `platform/${sub}`;
/** Os servidores de uma conta (`userServers/{uid}/{servidor}`): entra e sai junto com a aprovação. */
export const userServerPath = (uid: string, serverId: string) => `userServers/${uid}/${serverId}`;
/** O servidor que prova que a conta é membro do Nimbo: um em que ela está aprovada. */
export const memberOfPath = (uid: string) => `memberOf/${uid}`;
