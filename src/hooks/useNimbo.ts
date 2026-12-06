import { useEffect, useMemo, useState } from 'react';
import {
  requestNimboEntry,
  watchNimboAdmin,
  watchNimboMember,
  watchNimboRefusals,
  watchNimboRefused,
  watchNimboRequests,
  type NimboRequest,
} from '../nimbo';

/**
 * A situação da conta no Nimbo: membro (null enquanto não chega) ou não, e se o pedido foi recusado.
 * Quem não é membro e não foi recusado tem o pedido de entrada feito sozinho, uma vez.
 */
export function useNimboEntry(uid: string, email: string, name: string) {
  const [member, setMember] = useState<boolean | null>(null);
  const [refused, setRefused] = useState<boolean | null>(null);
  useEffect(() => {
    const offs = [watchNimboMember(uid, setMember), watchNimboRefused(uid, setRefused)];
    return () => offs.forEach((off) => off());
  }, [uid]);
  useEffect(() => {
    if (member === false && refused === false && email) void requestNimboEntry(uid, email, name);
  }, [uid, email, name, member, refused]);
  return { member, refused: refused === true };
}

/** Administrador do Nimbo (o dono, ou quem ele nomeou), a fila de pedidos de entrada que ele vê e os recusados. */
export function useNimboAdmin(uid: string, nimboOwner: boolean, member: boolean) {
  const [named, setNamed] = useState(false);
  const [requests, setRequests] = useState<Record<string, NimboRequest>>({});
  useEffect(() => watchNimboAdmin(uid, setNamed), [uid]);
  const admin = member && (nimboOwner || named);
  const [refusals, setRefusals] = useState<Record<string, true>>({});
  useEffect(() => {
    if (!admin) {
      setRequests({});
      setRefusals({});
      return;
    }
    const offs = [watchNimboRequests(setRequests), watchNimboRefusals(setRefusals)];
    return () => offs.forEach((off) => off());
  }, [admin]);
  return useMemo(() => ({ nimboAdmin: admin, requests, refusals }), [admin, requests, refusals]);
}
