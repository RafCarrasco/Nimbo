import { MonitorPlay, Radio, UserPen } from 'lucide-react';
import { Modal } from '../ui/Modal';
import { DownloadApp } from './DownloadApp';

// Boas-vindas para quem acabou de ser aprovado: aparece uma vez, logo depois de a pessoa escolher o
// nome, com o mínimo para ela se achar.
export function Welcome({ name, onProfile, onClose }: { name: string; onProfile: () => void; onClose: () => void }) {
  return (
    <Modal
      title={`Que bom ter você aqui, ${name}!`}
      kicker="BOAS-VINDAS AO NIMBO"
      size="sm"
      className="welcome"
      onClose={onClose}
      footer={
        <button className="button primary" onClick={onClose}>
          Começar
        </button>
      }
    >
      <ul className="welcome-steps">
        <li>
          <span className="welcome-icon">
            <MonitorPlay size={18} />
          </span>
          <div>
            <strong>Entre num canal</strong>
            <small className="muted">Os canais ficam na barra da esquerda. Clique em um para entrar e ver quem está lá.</small>
          </div>
        </li>
        <li>
          <span className="welcome-icon live">
            <Radio size={18} />
          </span>
          <div>
            <strong>Assista ou transmita</strong>
            <small className="muted">
              Clique em quem está AO VIVO para assistir. Para transmitir, entre num canal e use os botões Tela e
              Webcam, no rodapé.
            </small>
          </div>
        </li>
        <li>
          <span className="welcome-icon">
            <UserPen size={18} />
          </span>
          <div>
            <strong>Deixe o perfil com a sua cara</strong>
            <small className="muted">Foto, cor do cartão, "sobre mim" e status: é o que os outros veem ao clicar em você.</small>
            <button className="link-button" onClick={onProfile}>
              Abrir meu perfil
            </button>
          </div>
        </li>
      </ul>
      <DownloadApp hint />
    </Modal>
  );
}
