import { useEffect, useState, useSyncExternalStore } from 'react';
import { Bell, Keyboard, LoaderCircle, LogOut, MonitorPlay, Palette, Smile, User, X } from 'lucide-react';
import { nicknameError, saveProfile, type CustomStatus, type Profile } from '../community';
import { desktop } from '../desktop';
import { autoIdleEnabled, IDLE_MINUTES, IDLE_WHERE, setAutoIdleEnabled } from '../hooks/useAutoIdle';
import { loadAppearance, saveAppearance, ZOOMS, type Appearance } from '../lib/appearance';
import { newer } from '../lib/changelog';
import {
  liveAlertsEnabled,
  setLiveAlertsEnabled,
  setSystemAlertsEnabled,
  systemAlertsEnabled,
  systemAlertsSupported,
} from '../lib/liveAlerts';
import {
  firesWhileTyping,
  holdShortcutsUntilReleased,
  keyCode,
  pauseShortcuts,
  readKeys,
  setShortcut,
  shortcutLabel,
  shortcutName,
  SHORTCUTS,
  shortcutsAvailable,
  shortcutsStore,
  type ShortcutAction,
} from '../lib/shortcuts';
import { playSound, setSoundsEnabled, soundsEnabled } from '../lib/sounds';
import { APP_VERSION, SITE_VERSION } from '../lib/version';
import type { CaptureSettings } from '../live/capture';
import { useDialogs } from '../ui/Modal';
import { useToast } from '../ui/Toast';
import { DownloadApp } from './DownloadApp';
import { StreamSettingsFields } from './Modals';
import { ProfileFields, profileDraft } from './ProfileEditor';

export type SettingsTab = 'profile' | 'appearance' | 'alerts' | 'stream' | 'shortcuts';
const TABS: Array<[SettingsTab, string, typeof User]> = [
  ['profile', 'Meu perfil', User],
  ['appearance', 'Aparência', Palette],
  ['alerts', 'Avisos e status', Bell],
  ['stream', 'Transmissão', MonitorPlay],
  ['shortcuts', 'Atalhos', Keyboard],
];

function Switch({
  title,
  hint,
  checked,
  disabled,
  onChange,
}: {
  title: string;
  hint: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <div className="settings-card">
      <label className="switch-row">
        <span className="switch-text">
          <strong>{title}</strong>
          <small className="muted">{hint}</small>
        </span>
        <input
          type="checkbox"
          className="switch"
          checked={checked}
          disabled={disabled}
          onChange={(e) => onChange(e.target.checked)}
        />
      </label>
    </div>
  );
}

// Atalhos globais: cada ação com a sua combinação. Clicar no botão começa a gravar; a próxima combinação
// apertada vira o atalho (Esc ou clicar fora desiste). Vale na hora e fica guardado neste aparelho.
function Shortcuts() {
  const toast = useToast();
  const { bindings, problems, shared } = useSyncExternalStore(shortcutsStore.subscribe, shortcutsStore.get);
  const [recording, setRecording] = useState<ShortcutAction | null>(null);
  // Ctrl, Alt e Shift já apertados, e o motivo de a última combinação não servir.
  const [held, setHeld] = useState('');
  const [refused, setRefused] = useState('');

  useEffect(() => {
    if (!recording) return;
    // Em pausa, o atalho que já existe chega aqui como tecla em vez de disparar a ação.
    pauseShortcuts(true);
    const stop = () => setRecording(null);
    // `pressed`: a tecla ainda está no fundo.
    const record = (e: KeyboardEvent, pressed: boolean) => {
      const keys = readKeys(e);
      if ('held' in keys) return setHeld(keys.held);
      if ('error' in keys) return setRefused(keys.error);
      // Os atalhos só voltam quando a tecla for solta (senão o atalho novo disparava na hora).
      if (pressed) holdShortcutsUntilReleased(keyCode(e));
      const taken = setShortcut(recording, keys.accelerator);
      if (taken) toast.info(`${shortcutName(taken)} ficou sem atalho: a combinação agora é de ${shortcutName(recording)}.`);
      stop();
    };
    const down = (e: KeyboardEvent) => {
      // A tecla é do atalho: não fecha a janela (Esc), não recarrega (F5), não abre menu (Alt).
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.repeat) return;
      if (e.key === 'Escape') return stop();
      record(e, true);
    };
    const up = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      // O Print Screen só avisa a página quando é solto: é aí que ele vira o atalho.
      if (e.code === 'PrintScreen') return record(e, false);
      const keys = readKeys(e);
      if ('held' in keys) setHeld(keys.held);
    };
    window.addEventListener('keydown', down, true);
    window.addEventListener('keyup', up, true);
    window.addEventListener('blur', stop);
    return () => {
      pauseShortcuts(false);
      window.removeEventListener('keydown', down, true);
      window.removeEventListener('keyup', up, true);
      window.removeEventListener('blur', stop);
      setHeld('');
      setRefused('');
    };
  }, [recording, toast]);

  if (!shortcutsAvailable)
    return (
      <div className="settings-card">
        <span className="switch-text">
          <strong>Atalhos só no app para Windows</strong>
          <small className="muted">
            {desktop
              ? 'Esta versão do app ainda não tem atalhos. Feche o Nimbo e abra de novo para atualizar.'
              : 'No app, uma combinação de teclas começa ou encerra a sua live, liga a webcam ou sai do canal mesmo com um jogo em tela cheia na frente. Uma página no navegador não enxerga o teclado fora dela.'}
          </small>
        </span>
        <DownloadApp />
      </div>
    );
  return (
    <>
      <small className="muted">
        Valem com o Nimbo atrás de outro programa, até de um jogo em tela cheia. Clique no botão de uma ação e
        aperte a tecla que quiser, sozinha ou com Ctrl, Alt e Shift: qualquer tecla do teclado serve, menos a
        tecla Windows. Esc desiste.
      </small>
      {SHORTCUTS.map(([action, title, hint]) => {
        const accelerator = bindings[action];
        const on = recording === action;
        const problem = on ? refused : problems[action];
        return (
          <div key={action} className="settings-card">
            <div className="switch-row plain">
              <span className="switch-text">
                <strong>{title}</strong>
                <small className="muted">{hint}</small>
                {problem && (
                  <small className="field-error" role="alert">
                    {problem}
                  </small>
                )}
                {!on && !problem && shared[action] && (
                  <small className="muted">
                    O Nimbo só escuta essa tecla: ela continua valendo nos outros programas.
                    {accelerator && firesWhileTyping(accelerator) && ' É tecla de escrever: o atalho dispara também quando você digita.'}
                  </small>
                )}
              </span>
              <button
                className={'shortcut-key' + (on ? ' recording' : '') + (!on && problem ? ' bad' : '')}
                aria-label={on ? `Gravando o atalho de ${title}` : `Atalho de ${title}`}
                onClick={() => setRecording(on ? null : action)}
                onBlur={() => on && setRecording(null)}
              >
                {on ? (held ? held + ' + …' : 'Aperte as teclas…') : accelerator ? shortcutLabel(accelerator) : 'Definir atalho'}
              </button>
              <button
                className="icon-button"
                title="Tirar o atalho"
                aria-label={`Tirar o atalho de ${title}`}
                disabled={!accelerator || on}
                onClick={() => setShortcut(action, '')}
              >
                <X size={15} />
              </button>
            </div>
          </div>
        );
      })}
      <small className="muted">
        Combinação com Ctrl ou Alt e tecla de função ficam só com o Nimbo enquanto ele estiver aberto, sem
        chegar aos outros programas: escolha uma que você não use no jogo. Tecla sozinha (uma letra, o Num
        Lock), combinação que quase todo programa usa (Ctrl+C, Alt+F4) e as que o Windows não deixa pegar (o
        F12, ou uma que outro programa já pegou) o Nimbo só escuta: valem nele e continuam valendo nos outros
        programas. Os atalhos ficam guardados neste aparelho.
      </small>
    </>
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
  const [liveAlerts, setLiveAlerts] = useState(liveAlertsEnabled);
  const [systemAlerts, setSystemAlerts] = useState(systemAlertsEnabled);
  const system = desktop ? 'do Windows' : 'do sistema';
  // No app, quem dá a permissão de notificação à página é o próprio app, do 0.6.2 em diante. Antes disso o
  // navegador embutido nega sozinho, sem perguntar, e a opção voltaria para desligada sem explicar.
  const systemNeedsUpdate = Boolean(desktop?.appVersion && newer('0.6.2', desktop.appVersion));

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
                  title="Aviso de live"
                  hint="Conectado num canal, você é avisado quando alguém começa uma live em outro canal da mesma categoria. Sem estar conectado, o Nimbo não avisa. Para não ser avisado de uma pessoa, desligue o sino no cartão dela."
                  checked={liveAlerts}
                  onChange={(on) => {
                    setLiveAlertsEnabled(on);
                    setLiveAlerts(on);
                  }}
                />
                <Switch
                  title={`Notificação ${system}`}
                  hint={
                    systemNeedsUpdate
                      ? 'Precisa do app 0.6.2 ou mais novo. Feche o Nimbo e abra de novo para atualizar.'
                      : systemAlertsSupported()
                        ? `Com o Nimbo minimizado ou atrás de outro programa, o aviso de live aparece também como notificação ${system}. Em não perturbe, não aparece.`
                        : 'Este aparelho não mostra notificações de páginas.'
                  }
                  checked={systemAlerts}
                  disabled={systemNeedsUpdate || !systemAlertsSupported()}
                  onChange={(on) =>
                    void setSystemAlertsEnabled(on).then((ok) => {
                      setSystemAlerts(ok);
                      if (on && !ok)
                        toast.info(
                          desktop
                            ? 'O Windows não deixou o Nimbo mostrar notificações.'
                            : 'As notificações do Nimbo estão bloqueadas neste navegador. Libere no cadeado ao lado do endereço e ligue de novo.',
                        );
                    })
                  }
                />
                <Switch
                  title="Ausente automático"
                  hint={`Depois de ${IDLE_MINUTES} min sem mexer ${IDLE_WHERE} você aparece como ausente, e volta ao mexer. Transmitindo, não.`}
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

            {tab === 'shortcuts' && <Shortcuts />}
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
