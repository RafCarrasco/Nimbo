// Bolinha de status no canto do avatar: verde (online), lua amarela (ausente), vermelha com traço
// (não perturbe) ou cinza (offline, que é também como os outros veem quem está invisível).
export function StatusDot({ online, status, big }: { online: boolean; status?: string; big?: boolean }) {
  const kind = !online ? '' : status === 'idle' ? ' idle' : status === 'dnd' ? ' dnd' : ' on';
  return <span className={'status-dot' + kind + (big ? ' big' : '')} aria-hidden />;
}
