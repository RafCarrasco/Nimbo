// "Saúde do motor": como o motor do app está mandando uma live, numa linha de texto. Quem transmite
// publica essa linha junto da live (LiveRoom.publishHealth) e ela aparece no "Copiar diagnóstico" de
// quem assiste, para dar para saber de fora por que a imagem está como está.
//
// Motivo: em 29/11/2026 a live de um amigo ficava em 360p com a rede ótima e não havia como ver, de
// fora, o que o motor dele estava decidindo. Foram duas versões do app até achar.
export type EngineState = {
  viewers?: number;
  // Nome do codificador e resolução em uso, como o motor informa ("NVIDIA H.264 Encoder MFT 1920x1080").
  encoder?: string;
  // Bits por segundo: a taxa pedida ao codificador e a que ele produziu no último segundo.
  targetBitrate?: number;
  producedBitrate?: number;
  // Do app 0.5.9 em diante: a menor banda em que o motor confia entre os espectadores e o teto por
  // perda alta em vigor (0 ou ausente = nenhum).
  lowestEstimate?: number;
  lossLimit?: number;
};

const mbps = (bps: number | undefined) => ((bps || 0) / 1e6).toFixed(1);

/** Exemplo: "NVIDIA H.264 Encoder MFT 1920x1080 | alvo 8.0 Mbps | produzido 1.2 | espectadores 3 | menor banda 12.0". */
export function healthLine(state: EngineState): string {
  if (!state.encoder) return '';
  const parts = [
    state.encoder.slice(0, 80),
    `alvo ${mbps(state.targetBitrate)} Mbps`,
    `produzido ${mbps(state.producedBitrate)}`,
    `espectadores ${state.viewers ?? 0}`,
  ];
  if (state.lowestEstimate) parts.push(`menor banda ${mbps(state.lowestEstimate)}`);
  if (state.lossLimit) parts.push(`freio por perda ${mbps(state.lossLimit)}`);
  return parts.join(' | ').slice(0, 200);
}
