import {useEffect, useRef} from 'react';
import {invoke} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {Terminal} from '@xterm/xterm';
import {FitAddon} from '@xterm/addon-fit';
import '@xterm/xterm/css/xterm.css';
import type {Subscription} from './ProviderAccounts';

export type Theme = 'light' | 'dark';
const terminalThemes = {
  dark: {background:'#202125', foreground:'#edf0f5', cursor:'#a9c9f6'},
  light: {background:'#f4f6fa', foreground:'#242b36', cursor:'#235b9e', black:'#242b36', white:'#535d6c', brightBlack:'#566172', brightWhite:'#354664'},
};

export function Shell({id, task, login, active, notify, onExit, theme, provider, usage}:{id:string;task?:string;login:boolean;active:boolean;notify:(s:string)=>void;onExit:()=>void;theme:Theme;provider?:Subscription;usage?:boolean}) {
  const host=useRef<HTMLDivElement>(null);
  const resize=useRef<()=>void>(()=>{});
  const terminalRef=useRef<Terminal | null>(null);
  useEffect(()=>{
    const terminal=new Terminal({fontFamily:'ui-monospace, monospace',fontSize:12,cursorBlink:true,convertEol:false});
    terminalRef.current=terminal;
    const fit=new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(host.current!);
    let disposed=false;
    const unsubscribers:(()=>void)[]=[];
    resize.current=()=>{
      if (!host.current?.offsetWidth) return;
      fit.fit();
      void invoke('terminal_resize',{id,rows:terminal.rows,cols:terminal.cols}).catch(()=>{});
    };
    const observer=new ResizeObserver(resize.current);
    observer.observe(host.current!);
    const input=terminal.onData(data=>void invoke('terminal_write',{id,data}).catch(()=>{}));
    void (async()=>{
      try {
        const data=await listen<{id:string;bytes:number[]}>('terminal-data',event=>{
          if(event.payload.id===id) terminal.write(Uint8Array.from(event.payload.bytes));
        });
        if(disposed){void data();return;}
        unsubscribers.push(data);
        const closed=await listen<string>('terminal-closed',event=>{
          if(event.payload===id){terminal.writeln('\r\n[Session ended]');onExit();}
        });
        if(disposed){void closed();return;}
        unsubscribers.push(closed);
        await invoke('terminal_open',{id,task,login,provider,usage});
        if(disposed){await invoke('terminal_close',{id});return;}
        resize.current();
      }catch(error){if(!disposed){terminal.writeln(String(error));notify(String(error));}}
    })();
    return ()=>{disposed=true;input.dispose();observer.disconnect();unsubscribers.forEach(stop=>stop());terminalRef.current=null;terminal.dispose();void invoke('terminal_close',{id}).catch(()=>{});};
  },[id,task,login,provider,usage]);
  useEffect(()=>{if(terminalRef.current) terminalRef.current.options.theme=terminalThemes[theme];},[theme,id,task,login]);
  useEffect(()=>{if(active) requestAnimationFrame(resize.current);},[active]);
  return <div className="terminal" ref={host}/>;
}
