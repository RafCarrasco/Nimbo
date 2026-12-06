import { useEffect, useState } from 'react';
import { completeGoogleRedirect, observeUser, signInDevUser } from '../session';
import { proveMembership, rememberInvite, requestAccessWith, watchApproval, watchOne } from '../community';
import { errorMessage } from '../lib/errors';
import type { Server } from '../lib/paths';
import { reloadIfOutdated } from '../lib/version';

export type AuthState = {
  ready: boolean;
  uid: string;
  email: string;
  // null enquanto a aprovação ainda está sendo consultada.
  approved: boolean | null;
  // O proprietário baniu esta conta: ela não consegue pedir acesso.
  banned: boolean;
  // O pedido de entrada foi para a fila de um grupo (veio por convite).
  invited: boolean;
  error: string;
};

export function useAuth(server: Server): AuthState {
  const [user, setUser] = useState<{ uid: string; email: string; name: string } | null>(null);
  const [banned, setBanned] = useState(false);
  const [invited, setInvited] = useState(false);
  // O código do convite sai do link (?convite=) e fica guardado: o login passa por outra página.
  const [invite] = useState(rememberInvite);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState('');
  // A aprovação fica associada ao uid; trocar de conta nunca reaproveita o estado anterior.
  const [approval, setApproval] = useState<{ uid: string; value: boolean } | null>(null);

  useEffect(() => {
    void completeGoogleRedirect().catch((e) => setError(errorMessage(e)));
    void signInDevUser().catch((e) => setError(errorMessage(e)));
    return observeUser((u) => {
      setUser(u ? { uid: u.uid, email: u.email || '', name: u.displayName || '' } : null);
      setReady(true);
    });
  }, []);

  const uid = user?.uid || '';
  const email = user?.email || '';
  const name = user?.name || '';
  useEffect(() => {
    if (!uid) return;
    setBanned(false);
    return watchOne<unknown>(`${server.root}/banned/${uid}`, (value) => setBanned(value !== null));
  }, [server, uid]);
  useEffect(() => {
    if (!uid) return;
    let requested = false;
    let live = true;
    const stop = watchApproval(
      server,
      uid,
      (value) => {
        if (value) {
          // Aprovada: antes de abrir a comunidade, a conta aponta o servidor que prova que ela é membro do
          // Nimbo. Sem isso o banco recusa perfis, fotos e presença.
          void proveMembership(server, uid).then(
            () => live && setApproval({ uid, value }),
            (e) => live && setError(errorMessage(e)),
          );
          return;
        }
        setApproval({ uid, value });
        // Só registra a solicitação quando ainda não aprovado, para não recriá-la a cada login.
        if (!value && !requested && email) {
          requested = true;
          void requestAccessWith(server, uid, email, name, invite).then(
            (roleId) => setInvited(Boolean(roleId)),
            () => {},
          );
        }
      },
      // Leitura da própria aprovação recusada. Pode ser o banco que mudou de formato com esta página
      // aberta: havendo versão nova publicada, recarrega para pegá-la em vez de mostrar o erro.
      (e) => void reloadIfOutdated().then((reloaded) => reloaded || setError(errorMessage(e))),
    );
    return () => {
      live = false;
      stop();
    };
  }, [server, uid, email, name, invite]);

  return {
    ready,
    uid,
    email,
    approved: approval && approval.uid === uid ? approval.value : null,
    banned,
    invited,
    error,
  };
}
