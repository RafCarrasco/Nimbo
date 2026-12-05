import { createContext, useContext } from 'react';
import { MAIN_SERVER, serverOf, type Server } from '../lib/paths';

// O servidor aberto na tela. Quem lê ou grava dados de servidor (canais, cargos, membros) pega daqui.
const ServerContext = createContext<Server>(serverOf(MAIN_SERVER));
export const ServerProvider = ServerContext.Provider;
export const useServer = () => useContext(ServerContext);
