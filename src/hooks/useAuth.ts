import { useEffect, useState } from 'react';
import { completeGoogleRedirect, observeUser, signInDevUser } from '../session';
import { proveMembership, watchApproval } from '../community';
import { errorMessage } from '../lib/errors';
import type { Server } from '../lib/paths';
import { reloadIfOutdated } from '../lib/version';

/** A conta que entrou (login com Google). Nada aqui depende de servidor. */
export type AuthState = {
  ready: boolean;
  uid: string;
  email: string;
  // Nome da conta Google, para quem aprova reconhecer a pessoa.
  name: string;
  error: string;
};

export function useAuth(): AuthState {
  const [user, setUser] = useState<{ uid: string; email: string; name: string } | null>(null);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    void completeGoogleRedirect().catch((e) => setError(errorMessage(e)));
    void signInDevUser().catch((e) => setError(errorMessage(e)));
    return observeUser((u) => {
      setUser(u ? { uid: u.uid, email: u.email || '', name: u.displayName || '' } : null);
      setReady(true);
    });
  }, []);

  return { ready, uid: user?.uid || '', email: user?.email || '', name: user?.name || '', error };
}

/** O acesso de uma conta a um servidor. */
export type AccessState = {
  // null enquanto a aprovação ainda está sendo consultada.
  approved: boolean | null;
  error: string;
};

/**
 * Acompanha a aprovação da conta em `server`. `enabled`: só começa quando já se sabe qual é o servidor
 * (a lista de servidores da conta chegou).
 */
export function useAccess(server: Server, uid: string, enabled: boolean): AccessState {
  const [error, setError] = useState('');
  // A aprovação fica associada à conta e ao servidor; trocar um dos dois nunca reaproveita o estado anterior.
  const [approval, setApproval] = useState<{ key: string; value: boolean } | null>(null);
  const key = `${uid}@${server.id}`;

  useEffect(() => {
    if (!uid || !enabled) return;
    let live = true;
    const stop = watchApproval(
      server,
      uid,
      (value) => {
        if (value) {
          // Aprovada: antes de abrir a comunidade, a conta aponta o servidor que prova que ela é membro do
          // Nimbo. Sem isso o banco recusa perfis, fotos e presença.
          void proveMembership(server, uid).then(
            () => live && setApproval({ key, value }),
            (e) => live && setError(errorMessage(e)),
          );
          return;
        }
        // Sem aprovação não há pedido automático: entra-se num servidor por convite (ver Account, no App).
        setApproval({ key, value });
      },
      // Leitura da própria aprovação recusada. Pode ser o banco que mudou de formato com esta página
      // aberta: havendo versão nova publicada, recarrega para pegá-la em vez de mostrar o erro.
      (e) => void reloadIfOutdated().then((reloaded) => reloaded || setError(errorMessage(e))),
    );
    return () => {
      live = false;
      stop();
    };
  }, [server, uid, enabled, key]);

  return { approved: approval && approval.key === key ? approval.value : null, error };
}
