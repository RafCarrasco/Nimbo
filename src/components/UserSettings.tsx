import { useEffect, useState } from 'react';
import { Bell, LoaderCircle, LogOut, MonitorPlay, Palette, Smile, User, X } from 'lucide-react';
import { nicknameError, saveProfile, type CustomStatus, type Profile } from '../community';
import { autoIdleEnabled, IDLE_MINUTES, setAutoIdleEnabled } from '../hooks/useAutoIdle';
import { loadAppearance, saveAppearance, ZOOMS, type Appearance } from '../lib/appearance';
import { playSound, setSoundsEnabled, soundsEnabled } from '../lib/sounds';
import { APP_VERSION, SITE_VERSION } from '../lib/version';
import type { CaptureSettings } from '../live/capture';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';
import { StreamSettingsFields } from './Modals';
import { ProfileFields, profileDraft } from './ProfileEditor';

export type SettingsTab = 'profile' | 'appearance' | 'alerts' | 'stream';
const TABS: Array<[SettingsTab, string, typeof User]> = [
  ['profile', 'Meu perfil', User],
  ['appearance', 'Aparência', Palette],
  ['alerts', 'Avisos e status', Bell],
  ['stream', 'Transmissão', MonitorPlay],
];

function Switch({
  title,
  hint,
  checked,
  onChange,
}: {
  title: string;
  hint: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <div className="settings-card">
      <label className="switch-row">
        <span className="switch-text">
          <strong>{title}</strong>
          <small className="muted">{hint}</small>
        </span>
        <input type="checkbox" className="switch" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      </label>
    </div>
  );
}

// Configurações da pessoa, num lugar só: perfil, aparência, avisos e transmissão. O perfil vai para o
// banco (é o que os outros veem); o resto fica guardado neste aparelho e vale na hora.
export function UserSettings({
  uid,
  profile,
  photo,
  custom,
  initial,
  covered,
  capture,
  live,
  onCapture,
  onCustom,
  onSignOut,
  onClose,
}: {
  uid: string;
  // O perfil como a pessoa gravou (sem o apelido dado pelo proprietário).
  profile: Profile;
  photo?: string;
  // Status personalizado em vigor.
  custom?: CustomStatus;
  initial: SettingsTab;
  // Outra janela aberta por cima (o editor do status): o Esc é dela.
  covered: boolean;
  capture: CaptureSettings;
  live: boolean;
  onCapture: (settings: CaptureSettings) => void;
  onCustom: () => void;
  onSignOut: () => void;
  onClose: () => void;
}) {
  const toast = useToast();
  const dialogs = useDialogs();
  const [tab, setTab] = useState(initial);
  const saved = profileDraft(profile);
  const [draft, setDraft] = useState(saved);
  const [saving, setSaving] = useState(false);
  const changed = draft.name.trim() !== saved.name || draft.accent !== saved.accent || draft.about.trim() !== saved.about;
  const [appearance, setAppearance] = useState<Appearance>(loadAppearance);
  const [sounds, setSounds] = useState(soundsEnabled);
  const [autoIdle, setAutoIdle] = useState(autoIdleEnabled);

  const look = (next: Appearance) => {
    setAppearance(next);
    saveAppearance(next);
  };
  const save = () => {
    if (nicknameError(draft.name)) return;
    setSaving(true);
    void saveProfile(uid, draft.name, { accent: draft.accent, about: draft.about })
      .then(
        () => toast.success('Perfil atualizado'),
        (e) => toast.error(e),
      )
      .finally(() => setSaving(false));
  };
  // Depois de salvar, o rascunho acompanha o que o banco devolveu.
  useEffect(() => {
    if (!saving) setDraft(profileDraft(profile));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profile.displayName, profile.accent, profile.about]);

  const close = async () => {
    if (changed) {
      const ok = await dialogs.confirm({
        title: 'Sair sem salvar?',
        message: 'As alterações do seu perfil ainda não foram salvas.',
        confirmLabel: 'Sair sem salvar',
        danger: true,
      });
      if (!ok) return;
    }
    onClose();
  };
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && !covered && void close();
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });

  const title = TABS.find(([id]) => id === tab)![1];
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && void close()}>
      <section className="modal settings-modal user-settings" role="dialog" aria-modal="true" aria-label="Configurações">
        <nav className="settings-nav" aria-label="Seções">
          <span className="settings-nav-title">Configurações</span>
          {TABS.map(([id, label, Icon]) => (
            <button key={id} className={tab === id ? 'on' : ''} onClick={() => setTab(id)}>
              <Icon size={15} /> {label}
            </button>
          ))}
          <button className="danger push-bottom" onClick={onSignOut}>
            <LogOut size={15} /> Sair da conta
          </button>
          <small className="settings-version muted">
            {APP_VERSION ? `App ${APP_VERSION} · site ${SITE_VERSION}` : `Nimbo ${SITE_VERSION}`}
          </small>
        </nav>
        <div className="settings-main">
          <header className="settings-head">
            <h2>{title}</h2>
            <button className="icon-button" aria-label="Fechar" onClick={() => void close()}>
              <X size={18} />
            </button>
          </header>
          <div className="settings-body">
            {tab === 'profile' && (
              <>
                <ProfileFields uid={uid} photo={photo} draft={draft} onChange={setDraft} />
                <div className="settings-card">
                  <div className="switch-row plain">
                    <span className="switch-text">
                      <strong>
                        <Smile size={14} /> Status personalizado
                      </strong>
                      <small className="muted">
                        {custom
                          ? [custom.emoji, custom.text].filter(Boolean).join(' ')
                          : 'Uma frase e um emoji ao lado do seu nome, com hora para sair.'}
                      </small>
                    </span>
                    <button className="button ghost small" onClick={onCustom}>
                      {custom ? 'Editar' : 'Definir'}
                    </button>
                  </div>
                </div>
              </>
            )}

            {tab === 'appearance' && (
              <>
                <div className="option-group">
                  <span className="option-label">TAMANHO DA INTERFACE</span>
                  <div className="segmented wide">
                    {ZOOMS.map((zoom) => (
                      <button
                        key={zoom}
                        className={appearance.zoom === zoom ? 'on' : ''}
                        aria-pressed={appearance.zoom === zoom}
                        onClick={() => look({ ...appearance, zoom })}
                      >
                        {zoom}%
                      </button>
                    ))}
                  </div>
                  <small className="muted">Aumenta ou diminui tudo: textos, botões e listas. O vídeo das lives não muda de qualidade.</small>
                </div>
                <Switch
                  title="Modo compacto"
                  hint="Linhas mais baixas na lista de canais e de pessoas, para caber mais na tela."
                  checked={appearance.compact}
                  onChange={(compact) => look({ ...appearance, compact })}
                />
                <small className="muted">A aparência fica guardada neste aparelho.</small>
              </>
            )}

            {tab === 'alerts' && (
              <>
                <Switch
                  title="Avisos sonoros"
                  hint="Um som curto quando alguém entra ou sai do canal e quando uma live começa."
                  checked={sounds}
                  onChange={(on) => {
                    setSoundsEnabled(on);
                    setSounds(on);
                    if (on) playSound('join');
                  }}
                />
                <Switch
                  title="Ausente automático"
                  hint={`Depois de ${IDLE_MINUTES} min sem mexer no Nimbo você aparece como ausente, e volta ao mexer. Transmitindo, não.`}
                  checked={autoIdle}
                  onChange={(on) => {
                    setAutoIdleEnabled(on);
                    setAutoIdle(on);
                  }}
                />
                <small className="muted">Estas escolhas ficam guardadas neste aparelho.</small>
              </>
            )}

            {tab === 'stream' && <StreamSettingsFields settings={capture} live={live} onChange={onCapture} />}
          </div>
          {tab === 'profile' && changed && (
            <div className="save-bar" role="status">
              <span>Cuidado: há alterações não salvas.</span>
              <button className="button ghost" disabled={saving} onClick={() => setDraft(saved)}>
                Desfazer
              </button>
              <button className="button primary" disabled={saving || Boolean(nicknameError(draft.name))} onClick={save}>
                {saving && <LoaderCircle size={15} className="spin" />} Salvar alterações
              </button>
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
