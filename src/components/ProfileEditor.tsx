import { useState } from 'react';
import { Check, LoaderCircle, Plus } from 'lucide-react';
import {
  ABOUT_MAX,
  ACCENTS,
  CUSTOM_MAX,
  NICKNAME_MAX,
  nicknameError,
  saveProfile,
  setCustomStatus,
  type CustomStatus,
  type Profile,
} from '../community';
import { errorMessage } from '../lib/errors';
import { Modal } from '../ui/Modal';
import { AvatarPicker } from './Avatar';

// "Seu perfil": foto, nome, cor do topo do cartão e "sobre mim". É o que os outros veem ao clicar em você.
export function ProfileEditor({
  uid,
  profile,
  photo,
  onSaved,
  onClose,
}: {
  uid: string;
  // O perfil como a pessoa gravou (sem o apelido dado pelo proprietário).
  profile: Profile;
  photo?: string;
  onSaved: () => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(profile.displayName);
  const [accent, setAccent] = useState(profile.accent || '');
  const [about, setAbout] = useState(profile.about || '');
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  // Cor escolhida fora da paleta (pelo seletor do sistema).
  const other = Boolean(accent) && !ACCENTS.includes(accent);
  const save = () => {
    const invalid = nicknameError(name);
    if (invalid) return setError(invalid);
    setSaving(true);
    void saveProfile(uid, name, { accent, about })
      .then(onSaved)
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setSaving(false));
  };
  return (
    <Modal
      title="Seu perfil"
      kicker="CONTA"
      size="sm"
      onClose={onClose}
      footer={
        <>
          <button className="button ghost" onClick={onClose}>
            Cancelar
          </button>
          <button className="button primary" disabled={saving} onClick={save}>
            {saving && <LoaderCircle size={16} className="spin" />}
            Salvar
          </button>
        </>
      }
    >
      <div className="profile-editor">
        <div className="profile-banner" style={accent ? { background: accent } : undefined} />
        <AvatarPicker uid={uid} name={name || profile.displayName} photo={photo} />
        <label className="field">
          <span>NOME</span>
          <input
            maxLength={NICKNAME_MAX}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setError('');
            }}
          />
        </label>
        <div className="option-group">
          <span className="option-label">COR DO SEU CARTÃO</span>
          <div className="palette">
            {ACCENTS.map((swatch, i) => {
              // A primeira é a cor do Nimbo: vale para quem não escolheu nenhuma.
              const on = accent ? accent === swatch : i === 0;
              return (
                <button
                  key={swatch}
                  className={'palette-swatch' + (on ? ' on' : '')}
                  style={{ background: swatch }}
                  aria-label={'Cor ' + swatch}
                  aria-pressed={on}
                  onClick={() => setAccent(i === 0 ? '' : swatch)}
                >
                  {on && <Check size={14} />}
                </button>
              );
            })}
            <label
              className={'palette-swatch palette-custom' + (other ? ' on' : '')}
              style={other ? { background: accent } : undefined}
              title="Outra cor"
            >
              {other ? <Check size={14} /> : <Plus size={15} />}
              <input
                type="color"
                aria-label="Outra cor"
                value={accent || ACCENTS[0]}
                onChange={(e) => setAccent(e.target.value.toLowerCase())}
              />
            </label>
          </div>
        </div>
        <label className="field">
          <span>SOBRE MIM</span>
          <textarea
            rows={3}
            maxLength={ABOUT_MAX}
            placeholder="Uma frase sobre você, o que joga, quando costuma aparecer…"
            value={about}
            onChange={(e) => setAbout(e.target.value)}
          />
          <small className="muted field-count">
            {about.length}/{ABOUT_MAX}
          </small>
        </label>
        {error && <p className="field-error">{error}</p>}
      </div>
    </Modal>
  );
}

const EMOJIS = [
  ...['😀', '😂', '😎', '🥳', '😴', '🤔', '😤', '😭', '🤒', '🤫', '🔥', '❤️'],
  ...['👍', '👀', '🎮', '🕹️', '🏆', '⚽', '🎧', '🎵', '🎬', '📺', '💻', '📚'],
  ...['💼', '🏠', '🚗', '✈️', '🍕', '🍔', '☕', '🍺', '🌙', '☀️', '🌧️', '⏰'],
  ...['📵', '🔕', '🛠️', '💤', '🧠', '💪', '🙏', '🎉', '⭐', '🚀', '🐶', '🐱'],
];
const MINUTE = 60 * 1000;
type Expiry = 'never' | 'keep' | '30m' | '1h' | '4h' | 'today';
// Até quando o status vale. "Hoje" é até a meia-noite daqui.
function untilOf(choice: Expiry, kept: number | undefined, now = Date.now()) {
  if (choice === 'keep') return kept;
  if (choice === '30m') return now + 30 * MINUTE;
  if (choice === '1h') return now + 60 * MINUTE;
  if (choice === '4h') return now + 240 * MINUTE;
  if (choice === 'today') return new Date(now).setHours(24, 0, 0, 0);
  return undefined;
}
const clock = (at: number) => new Date(at).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });

// Status personalizado: uma frase com emoji embaixo do nome, que some sozinha no prazo escolhido.
export function CustomStatusEditor({
  uid,
  current,
  onSaved,
  onClose,
}: {
  uid: string;
  // O status em vigor, se houver.
  current?: CustomStatus;
  onSaved: (text: string) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState(current?.text || '');
  const [emoji, setEmoji] = useState(current?.emoji || '');
  const [expiry, setExpiry] = useState<Expiry>(current?.until ? 'keep' : 'never');
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const run = (custom: CustomStatus | null, done: string) => {
    setSaving(true);
    void setCustomStatus(uid, custom)
      .then(() => onSaved(done))
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setSaving(false));
  };
  const empty = !text.trim() && !emoji;
  return (
    <Modal
      title="Status personalizado"
      kicker="CONTA"
      size="sm"
      onClose={onClose}
      footer={
        <>
          {current && (
            <button className="button ghost danger-text" disabled={saving} onClick={() => run(null, 'Status limpo')}>
              Limpar status
            </button>
          )}
          <button className="button ghost" onClick={onClose}>
            Cancelar
          </button>
          <button
            className="button primary"
            disabled={saving || empty}
            onClick={() => run({ text, emoji, until: untilOf(expiry, current?.until) }, 'Status atualizado')}
          >
            {saving && <LoaderCircle size={16} className="spin" />}
            Salvar
          </button>
        </>
      }
    >
      <form
        className="custom-editor"
        onSubmit={(e) => {
          e.preventDefault();
          if (!empty && !saving) run({ text, emoji, until: untilOf(expiry, current?.until) }, 'Status atualizado');
        }}
      >
        <div className="option-group">
          <span className="option-label">O QUE ESTÁ ROLANDO?</span>
          <div className="custom-input">
            <span className="custom-emoji" aria-hidden>
              {emoji || '💬'}
            </span>
            <input
              autoFocus
              aria-label="Frase do status"
              maxLength={CUSTOM_MAX}
              placeholder="No trabalho até as 18h"
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                setError('');
              }}
            />
          </div>
        </div>
        <div className="option-group">
          <span className="option-label">EMOJI</span>
          <div className="emoji-grid" role="group" aria-label="Emoji do status">
            {EMOJIS.map((item) => (
              <button
                key={item}
                type="button"
                className={emoji === item ? 'on' : ''}
                aria-pressed={emoji === item}
                aria-label={'Emoji ' + item}
                onClick={() => setEmoji(emoji === item ? '' : item)}
              >
                {item}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          <span>LIMPAR DEPOIS DE</span>
          <select value={expiry} onChange={(e) => setExpiry(e.target.value as Expiry)}>
            {current?.until && <option value="keep">Manter como está (até {clock(current.until)})</option>}
            <option value="never">Não limpar</option>
            <option value="30m">30 minutos</option>
            <option value="1h">1 hora</option>
            <option value="4h">4 horas</option>
            <option value="today">Hoje</option>
          </select>
        </label>
        <small className="muted">Aparece embaixo do seu nome para quem pode ver você, enquanto você estiver online.</small>
        {error && <p className="field-error">{error}</p>}
      </form>
    </Modal>
  );
}
