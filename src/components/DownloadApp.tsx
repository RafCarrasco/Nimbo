import { Download } from 'lucide-react';
import { desktop } from '../desktop';

// O instalador da versão mais recente, direto do Release público (o mesmo lugar de onde o app se
// atualiza). O endereço não muda entre versões.
export const APP_DOWNLOAD = 'https://github.com/RafCarrasco/Nimbo/releases/latest/download/Nimbo-Setup.exe';

/** Botão para baixar o app. Só aparece no navegador, e só no Windows (é onde o app existe). */
export function DownloadApp({ hint }: { hint?: boolean }) {
  if (desktop || !/Windows/i.test(navigator.userAgent)) return null;
  return (
    <div className="download-app">
      <a className="button ghost" href={APP_DOWNLOAD} rel="noreferrer">
        <Download size={15} /> Baixar o Nimbo para Windows
      </a>
      {hint && <small className="muted">No app a live sai com mais qualidade e com o som do jogo.</small>}
    </div>
  );
}
