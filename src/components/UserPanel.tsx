import {
  Link,
  LoaderCircle,
  LogOut,
  MonitorUp,
  PhoneOff,
  ScreenShare,
  ScreenShareOff,
  Settings,
  Settings2,
  Signal,
  Video,
  VideoOff,
  WifiOff,
} from 'lucide-react';
import { useCallback, useRef, useState } from 'react';
import { STATUS_LABEL, type CustomStatus, type Status } from '../community';
import type { StreamKind } from '../live/capture';
import { APP_VERSION, SITE_VERSION } from '../lib/version';

// Navegadores de celular não têm captura de tela: lá só a webcam.
const canShareScreen = typeof navigator.mediaDevices?.getDisplayMedia === 'function';
import { Avatar } from './Avatar';
import { ProfileCard } from './ProfileCard';
import { StatusDot } from './StatusDot';

// Rodapé da barra lateral: conexão com o canal, controles de transmissão e conta.
export function UserPanel({
  channelName,
  joined,
  online,
  liveKinds,
  onSwap,
  busy,
  nickname,
  photo,
  accent,
  custom,
  roleLabel,
  status,
  onStatus,
  onCustom,
  onClearCustom,
  onLeave,
  onToggle,
  onStreamSettings,
  onInvite,
  onProfile,
  onSignOut,
}: {
  channelName: string;
  joined: boolean;
  online: boolean;
  liveKinds: Record<StreamKind, boolean>;
  onSwap: () => void;
  busy: '' | 'joining' | 'starting';
  nickname: string;
  photo?: string;
  // Cor do topo do cartão e status personalizado em vigor (frase e emoji).
  accent?: string;
  custom?: CustomStatus;
  roleLabel: string;
  // Status escolhido pela conta (null enquanto carrega).
  status: Status | null;
  onStatus: (status: Status) => void;
  onCustom: () => void;
  onClearCustom: () => void;
  onLeave: () => void;
  onToggle: (kind: StreamKind) => void;
  onStreamSettings: () => void;
  onInvite: () => void;
  onProfile: () => void;
  onSignOut: () => void;
}) {
  // Cartão de perfil (status, editar, sair): abre ao clicar na foto ou no nome.
  const [card, setCard] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const closeCard = useCallback(() => setCard(false), []);
  const ScreenIcon = liveKinds.screen ? ScreenShareOff : ScreenShare;
  const CameraIcon = liveKinds.camera ? VideoOff : Video;
  const live = liveKinds.screen || liveKinds.camera;
  return (
    <footer className="user-panel">
      {joined && (
        <div className="voice-panel">
          <div className="connection-row">
            <span className={'connection ' + (online ? (live ? 'live' : 'ok') : 'offline')}>
              {online ? <Signal size={16} /> : <WifiOff size={16} />}
            </span>
            <div className="connection-text">
              <strong>{!online ? 'Reconectando…' : live ? 'Ao vivo' : 'Conectado'}</strong>
              <small>{channelName}</small>
            </div>
            <button
              className="icon-button"
              title="Copiar convite"
              aria-label="Copiar convite"
              onClick={onInvite}
            >
              <Link size={16} />
            </button>
            <button
              className="icon-button danger"
              title="Sair do canal"
              aria-label="Sair do canal"
              onClick={onLeave}
            >
              <PhoneOff size={16} />
            </button>
          </div>
          <div className="stream-buttons">
            <button
              className={'stream-button' + (liveKinds.camera ? ' live' : '')}
              disabled={busy !== ''}
              aria-pressed={liveKinds.camera}
              title={liveKinds.camera ? 'Desligar webcam' : 'Ligar webcam'}
              onClick={() => onToggle('camera')}
            >
              <CameraIcon size={18} />
              <span>Webcam</span>
            </button>
            {canShareScreen && (
            <button
              className={'stream-button' + (liveKinds.screen ? ' live' : '')}
              disabled={busy !== ''}
              aria-pressed={liveKinds.screen}
              title={liveKinds.screen ? 'Encerrar transmissão' : 'Compartilhar tela'}
              onClick={() => onToggle('screen')}
            >
              {busy === 'starting' ? <LoaderCircle size={18} className="spin" /> : <ScreenIcon size={18} />}
              <span>{liveKinds.screen ? 'Encerrar' : 'Tela'}</span>
            </button>
            )}
            {liveKinds.screen && (
              <button
                className="stream-button square"
                disabled={busy !== ''}
                title="Trocar tela ou janela sem encerrar a live"
                aria-label="Trocar tela ou janela"
                onClick={onSwap}
              >
                <MonitorUp size={18} />
              </button>
            )}
            <button
              className="stream-button square"
              title="Configurações da transmissão"
              aria-label="Configurações da transmissão"
              onClick={onStreamSettings}
            >
              <Settings2 size={18} />
            </button>
          </div>
        </div>
      )}
      {card && status && (
        <ProfileCard
          anchor={opener}
          nickname={nickname}
          photo={photo}
          accent={accent}
          custom={custom}
          roleLabel={roleLabel}
          status={status}
          onStatus={onStatus}
          onCustom={onCustom}
          onClearCustom={onClearCustom}
          onProfile={onProfile}
          onSignOut={onSignOut}
          onClose={closeCard}
        />
      )}
      <div className="account-row">
        <button
          ref={opener}
          className="account-button"
          title="Seu perfil e status"
          aria-haspopup="dialog"
          aria-expanded={card}
          onClick={() => setCard((open) => !open)}
        >
          <span className="person-avatar">
            <Avatar photo={photo} name={nickname} />
            {status && <StatusDot online={status !== 'invisible'} status={status} />}
          </span>
          <span className="account-text">
            <strong>{nickname}</strong>
            <small>
              {custom
                ? [custom.emoji, custom.text].filter(Boolean).join(' ')
                : status
                  ? STATUS_LABEL[status]
                  : roleLabel}
            </small>
          </span>
        </button>
        <button className="icon-button" title="Configurações" aria-label="Configurações" onClick={onProfile}>
          <Settings size={16} />
        </button>
        <button className="icon-button" title="Sair da conta" aria-label="Sair da conta" onClick={onSignOut}>
          <LogOut size={16} />
        </button>
      </div>
      <div className="version-line" title={APP_VERSION ? `App ${APP_VERSION} · site ${SITE_VERSION}` : undefined}>
        Nimbo {APP_VERSION || SITE_VERSION}
      </div>
    </footer>
  );
}
