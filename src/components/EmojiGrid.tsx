// Emoji para o status de uma pessoa.
export const STATUS_EMOJIS = [
  ...['😀', '😂', '😎', '🥳', '😴', '🤔', '😤', '😭', '🤒', '🤫', '🔥', '❤️'],
  ...['👍', '👀', '🎮', '🕹️', '🏆', '⚽', '🎧', '🎵', '🎬', '📺', '💻', '📚'],
  ...['💼', '🏠', '🚗', '✈️', '🍕', '🍔', '☕', '🍺', '🌙', '☀️', '🌧️', '⏰'],
  ...['📵', '🔕', '🛠️', '💤', '🧠', '💪', '🙏', '🎉', '⭐', '🚀', '🐶', '🐱'],
];
// Emoji para um canal ou uma categoria.
export const PLACE_EMOJIS = [
  ...['🎮', '🕹️', '🏆', '⚽', '🏀', '🏎️', '🎯', '🎲', '♟️', '⚔️', '🔫', '🧩'],
  ...['🎧', '🎵', '🎤', '🎬', '📺', '🎥', '🍿', '💻', '🖥️', '📱', '🛠️', '🧪'],
  ...['💬', '📢', '📌', '📚', '🧠', '💼', '🏠', '🍕', '☕', '🍺', '🎉', '💤'],
  ...['⭐', '🔥', '🚀', '⚡', '❤️', '👑', '🛡️', '🔒', '👀', '😎', '😂', '🌙'],
];

/** Grade para escolher um emoji. Clicar de novo no escolhido tira. */
export function EmojiGrid({
  emojis,
  value,
  label,
  disabled,
  onChange,
}: {
  emojis: string[];
  value: string;
  label: string;
  disabled?: boolean;
  onChange: (emoji: string) => void;
}) {
  return (
    <div className="emoji-grid" role="group" aria-label={label}>
      {emojis.map((item) => (
        <button
          key={item}
          type="button"
          className={value === item ? 'on' : ''}
          aria-pressed={value === item}
          aria-label={'Emoji ' + item}
          disabled={disabled}
          onClick={() => onChange(value === item ? '' : item)}
        >
          {item}
        </button>
      ))}
    </div>
  );
}
