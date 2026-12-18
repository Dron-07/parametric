import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import type { ComponentPropsWithRef, KeyboardEvent, ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronRight, Eye, Gauge, Info, SlidersHorizontal } from 'lucide-react';
import { formatNumber } from '../lib/format';
import { effectiveModelContext, formatContextMemory, formatModelContext, recommendedContext } from '../lib/modelContext';
import { shortModelName } from '../lib/modelName';
import type { ModelInfo } from '../lib/types';
import { useStore } from '../state/store';
import { Modal } from './Modal';
import { RestartModelDialog, trapDialogTab } from './RestartModelDialog';
import { StatusDot } from './StatusDot';
import { Switch } from './Switch';
import './ModelMenu.css';

const effortLabels = new Map([
  ['off', 'Sin razonar'], ['minimal', 'Mínimo'], ['low', 'Bajo'], ['medium', 'Medio'],
  ['high', 'Alto'], ['xhigh', 'Extra'], ['max', 'Máximo'], ['on', 'Razonar'],
]);

const contextSizes = [4096, 8192, 16384, 32768, 65536, 131072, 262144];
const contextWarning = 'Usa mucha más memoria y puede hacer el modelo más lento. Con poca VRAM puede no llegar a cargar.';

function InfoTooltip({ label, description, menuItem = false }: { label: string; description: string; menuItem?: boolean }) {
  const id = useId();
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [position, setPosition] = useState({ left: 0, top: 0 });

  function place(icon: HTMLButtonElement) {
    const panel = icon.closest('.model-menu__panel')?.getBoundingClientRect();
    if (!panel) return;
    const viewport = document.documentElement;
    const width = Math.min(260, viewport.clientWidth - 16);
    const right = panel.right + 8;
    const left = panel.left - width - 8;
    setPosition({
      left: right + width <= viewport.clientWidth - 8 ? right : Math.max(8, left),
      top: Math.max(8, Math.min(icon.getBoundingClientRect().top, viewport.clientHeight - 104)),
    });
  }

  return <>
    <button type="button" className="model-menu__info" aria-label={label}
      role={menuItem ? 'menuitem' : undefined} tabIndex={menuItem ? -1 : undefined}
      aria-describedby={id} onPointerEnter={event => {
        place(event.currentTarget);
        setHovered(true);
      }} onPointerLeave={() => setHovered(false)} onFocus={event => {
        place(event.currentTarget);
        setFocused(true);
      }} onBlur={() => setFocused(false)}>
      <Info size={14} aria-hidden="true"/>
    </button>
    {createPortal(
      <span id={id} role="tooltip" className="model-menu__tooltip" style={position} hidden={!hovered && !focused}>
        {description}
      </span>,
      document.body,
    )}
  </>;
}

function effortLabel(effort: string | null) {
  if (effort === null) return 'Por defecto';
  return effortLabels.get(effort) ?? effort.charAt(0).toUpperCase() + effort.slice(1);
}

function canStart(model: ModelInfo) {
  return model.status === 'off' || model.status === 'error';
}

function menuItems(menu: HTMLElement | null) {
  return Array.from(menu?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]') ?? []);
}

function moveFocus(event: KeyboardEvent, menu: HTMLElement | null) {
  const items = menuItems(menu);
  if (!items.length) return;
  const index = items.findIndex(item => item === document.activeElement);
  switch (event.key) {
    case 'Home': items[0].focus(); break;
    case 'End': items[items.length - 1].focus(); break;
    case 'ArrowDown': items[(index + 1) % items.length].focus(); break;
    case 'ArrowUp': items[index <= 0 ? items.length - 1 : index - 1].focus(); break;
    default: return;
  }
  event.preventDefault();
}

function ChatSettingsDialog({ onClose }: { onClose(): void }) {
  const { state, actions } = useStore();
  const [systemPrompt, setSystemPrompt] = useState(state.activeChat?.systemPrompt ?? state.draftSystemPrompt);
  const [temperature, setTemperature] = useState(state.chatOptions.temperature);
  const [maxTokens, setMaxTokens] = useState(String(state.chatOptions.maxTokens ?? ''));
  const temperatureId = useId();
  const temperatureValueId = useId();

  return createPortal(
    <div onKeyDown={trapDialogTab}>
      <Modal open title="Ajustes del chat" onClose={onClose} width={460}>
        <form className="chat-settings" onSubmit={event => {
          event.preventDefault();
          actions.saveChatSettings({ systemPrompt, temperature, maxTokens: maxTokens === '' ? null : Number(maxTokens) });
          onClose();
        }}>
          <label className="chat-settings__field">
            Instrucciones de sistema
            <textarea autoFocus rows={6} placeholder="Ej.: responde en español, breve y directo"
              value={systemPrompt} onChange={event => setSystemPrompt(event.target.value)}/>
          </label>
          <div className="chat-settings__field">
            <div className="chat-settings__temperature">
              <label htmlFor={temperatureId}>Temperatura</label>
              <output id={temperatureValueId} htmlFor={temperatureId}>
                {temperature === null ? 'Por defecto del modelo' : formatNumber(temperature, 2)}
              </output>
              <button type="button" className="chat-settings__reset" onClick={() => setTemperature(null)}>Por defecto</button>
            </div>
            <input id={temperatureId} aria-describedby={temperatureValueId} type="range" min={0} max={2} step={0.05}
              value={temperature ?? 1} onChange={event => setTemperature(event.target.valueAsNumber)}/>
          </div>
          <label className="chat-settings__field">
            Longitud máxima de respuesta
            <span className="chat-settings__tokens">
              <input type="number" min={1} step={1} placeholder="Sin límite" value={maxTokens}
                onChange={event => setMaxTokens(event.target.value)}/>
              <span>tokens</span>
            </span>
          </label>
          <footer className="chat-settings__footer">
            <button type="button" onClick={onClose}>Cancelar</button>
            <button type="submit" className="chat-settings__save">Guardar</button>
          </footer>
        </form>
      </Modal>
    </div>,
    document.body,
  );
}

interface ModelMenuProps {
  renderTrigger(props: ComponentPropsWithRef<'button'>, effortText: string | null): ReactNode;
}

type Submenu = 'effort' | 'context';
type RestartChange = { name: string; description: string; apply(): void };

export function ModelMenu({ renderTrigger }: ModelMenuProps) {
  const { state, actions } = useStore();
  const [open, setOpen] = useState(false);
  const [activeSubmenu, setActiveSubmenu] = useState<Submenu | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [restartChange, setRestartChange] = useState<RestartChange | null>(null);
  const [position, setPosition] = useState({ right: 0, height: 300, submenuLeft: 300 });
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const submenu = useRef<HTMLDivElement>(null);
  const effortRow = useRef<HTMLButtonElement>(null);
  const contextRow = useRef<HTMLButtonElement>(null);
  const initialFocus = useRef<'first' | 'last'>('first');
  const focusSubmenu = useRef(false);
  const restoreRestartFocus = useRef<HTMLElement | null>(null);
  const menuId = useId();
  const effortMenuId = useId();
  const contextMenuId = useId();

  const selected = state.models.find(model => model.id === state.selectedModelId);
  const effectiveContext = selected ? effectiveModelContext(selected) : null;
  const scriptContext = selected?.scriptCtx ?? null;
  const contextOptions = contextSizes.filter(size => size <= (selected?.maxCtx ?? 131072));
  const recommendation = selected ? recommendedContext(selected, contextOptions) : null;
  const effortOpen = activeSubmenu === 'effort';
  const contextOpen = activeSubmenu === 'context';
  const reasoning = selected?.reasoning;
  const effort = state.chatOptions.effort ?? reasoning?.default ?? null;
  const levels = reasoning ? [
    ...(reasoning.toggle ? ['off'] : []),
    ...reasoning.levels,
    ...(reasoning.toggle && reasoning.levels.length === 0 ? ['on'] : []),
  ] : [];

  useLayoutEffect(() => {
    if (!open) return;
    function placeMenu() {
      const rect = root.current?.getBoundingClientRect();
      if (!rect) return;
      const viewport = document.documentElement.clientWidth;
      const width = Math.min(300, viewport - 16);
      const left = Math.max(8, rect.right - width);
      const rightEdge = left + width;
      const submenuLeft = rightEdge + width <= viewport - 8
        ? width
        : Math.max(8, left - width) - left;
      setPosition({ right: rect.right - rightEdge, height: Math.max(0, rect.top - 16), submenuLeft });
    }
    placeMenu();
    window.addEventListener('resize', placeMenu);
    const observer = new ResizeObserver(placeMenu);
    if (root.current?.parentElement) observer.observe(root.current.parentElement);
    return () => {
      window.removeEventListener('resize', placeMenu);
      observer.disconnect();
    };
  }, [open]);

  useLayoutEffect(() => {
    if (!open) return;
    const items = menuItems(menu.current);
    const item = initialFocus.current === 'last' ? items[items.length - 1] : items[0];
    item?.focus();
  }, [open]);

  useLayoutEffect(() => {
    if (!activeSubmenu || !focusSubmenu.current) return;
    focusSubmenu.current = false;
    const items = menuItems(submenu.current);
    (items.find(item => item.getAttribute('aria-checked') === 'true') ?? items[0] ?? submenu.current)?.focus();
  }, [activeSubmenu]);

  useLayoutEffect(() => {
    if (restartChange || !restoreRestartFocus.current) return;
    const target = restoreRestartFocus.current;
    restoreRestartFocus.current = null;
    if (target.isConnected) target.focus();
    else trigger.current?.focus();
  }, [restartChange]);

  useEffect(() => {
    if (!open || restartChange) return;
    function outside(event: PointerEvent) {
      if (event.target instanceof Node && !root.current?.contains(event.target)) {
        setOpen(false);
        setActiveSubmenu(null);
      }
    }
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, [open, restartChange]);

  function closeMenu() {
    trigger.current?.focus();
    setOpen(false);
    setActiveSubmenu(null);
  }

  function chooseModel(id: string) {
    actions.setSelectedModel(id);
    closeMenu();
  }

  function openSubmenuWithFocus(target: Submenu) {
    if (activeSubmenu === target) {
      const items = menuItems(submenu.current);
      (items.find(item => item.getAttribute('aria-checked') === 'true') ?? items[0] ?? submenu.current)?.focus();
    } else {
      focusSubmenu.current = true;
      setActiveSubmenu(target);
    }
  }

  function closeSubmenu() {
    if (submenu.current?.contains(document.activeElement)) {
      (contextOpen ? contextRow.current : effortRow.current)?.focus();
    }
    setActiveSubmenu(null);
  }

  function chooseContext(override: number | null, size: number) {
    if (!selected) return;
    const resetsOverride = override === null && selected.config.ctxOverride != null;
    if (size === effectiveContext && !resetsOverride) {
      closeMenu();
    } else if (selected.status === 'on' || selected.status === 'loading') {
      restoreRestartFocus.current = contextRow.current;
      setRestartChange({
        name: selected.name, description: `Se reiniciará con ${formatModelContext(size)} de contexto.`,
        apply: () => { void actions.setModelCtx(selected.id, override); },
      });
    } else {
      void actions.setModelCtx(selected.id, override);
      closeMenu();
    }
  }

  function chooseVision(enabled: boolean) {
    if (!selected) return;
    const apply = () => { void actions.setModelVision(selected.id, enabled); };
    if (selected.status === 'on' || selected.status === 'loading') {
      restoreRestartFocus.current = menu.current?.querySelector<HTMLButtonElement>('.model-menu__vision button') ?? null;
      setRestartChange({
        name: selected.name, description: enabled ? 'Se reiniciará con la visión activada.' : 'Se reiniciará con la visión desactivada.',
        apply,
      });
    } else {
      apply();
      closeMenu();
    }
  }

  function handleKeys(event: KeyboardEvent<HTMLDivElement>) {
    if (restartChange) return;
    if (!open) {
      if (event.target === trigger.current && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
        event.preventDefault();
        initialFocus.current = event.key === 'ArrowUp' ? 'last' : 'first';
        setOpen(true);
      }
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
      return;
    }
    const inSubmenu = submenu.current?.contains(document.activeElement);
    if (event.key === 'Tab') {
      if (!contextOpen || !inSubmenu) closeMenu();
      return;
    }
    if (!event.ctrlKey && !event.altKey && !event.metaKey && /^[1-9]$/.test(event.key)) {
      const model = state.models[Number(event.key) - 1];
      if (model) {
        event.preventDefault();
        chooseModel(model.id);
      }
      return;
    }
    if (event.key === 'ArrowLeft' && inSubmenu) {
      event.preventDefault();
      closeSubmenu();
    } else if (event.key === 'ArrowRight' && document.activeElement === effortRow.current) {
      event.preventDefault();
      openSubmenuWithFocus('effort');
    } else if (event.key === 'ArrowRight' && document.activeElement === contextRow.current) {
      event.preventDefault();
      openSubmenuWithFocus('context');
    } else {
      moveFocus(event, inSubmenu ? submenu.current : menu.current);
    }
  }

  return <>
    <div className="model-menu" ref={root} onKeyDown={handleKeys} onBlur={event => {
      if (!restartChange && event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) {
        setOpen(false);
        setActiveSubmenu(null);
      }
    }}>
      {renderTrigger({
        type: 'button',
        ref: trigger,
        'aria-haspopup': 'menu',
        'aria-expanded': open,
        'aria-controls': open ? menuId : undefined,
        onClick: () => {
          if (open) closeMenu();
          else {
            initialFocus.current = 'first';
            setOpen(true);
          }
        },
      }, reasoning ? effortLabel(effort) : null)}
      {open && <div className="model-menu__popup" style={{ right: position.right }} inert={restartChange !== null}>
        <div className="model-menu__panel model-menu__main" id={menuId} role="menu" aria-label="Modelos y ajustes"
          ref={menu} style={{ maxHeight: position.height }}>
          <div className="model-menu__models" role="group" aria-label="Modelos" onPointerEnter={closeSubmenu}>
            {state.models.map((model, index) => {
              const checked = model.id === selected?.id;
              const label = <>
                <StatusDot status={model.status}/>
                <span className="model-menu__name" title={model.name}>{shortModelName(model.name)}</span>
              </>;
              if (canStart(model)) return (
                <div key={model.id} className="model-menu__row" role="none">
                  {label}
                  {checked && <Check className="model-menu__check" size={16} strokeWidth={1.75} aria-hidden="true"/>}
                  <button type="button" role="menuitem" tabIndex={-1} className="model-menu__start"
                    aria-label={`Encender ${model.name}`} onFocus={closeSubmenu} onClick={() => {
                      chooseModel(model.id);
                      void actions.startModel(model.id);
                    }}>Encender</button>
                </div>
              );
              return <button key={model.id} type="button" role="menuitemradio" aria-checked={checked} tabIndex={-1}
                className="model-menu__row" onFocus={closeSubmenu} onClick={() => chooseModel(model.id)}>
                {label}
                {index < 9 && <span className="model-menu__muted" aria-hidden="true">{index + 1}</span>}
                {checked && <Check className="model-menu__check" size={16} strokeWidth={1.75} aria-hidden="true"/>}
              </button>;
            })}
          </div>
          <div className="model-menu__separator" role="separator"/>
          {reasoning && <button type="button" role="menuitem" tabIndex={-1} className="model-menu__row"
            ref={effortRow} aria-haspopup="menu" aria-expanded={effortOpen}
            aria-controls={effortOpen ? effortMenuId : undefined}
            onFocus={() => { if (contextOpen) closeSubmenu(); }}
            onPointerEnter={() => setActiveSubmenu('effort')} onClick={() => openSubmenuWithFocus('effort')}>
            <span className="model-menu__name">Esfuerzo</span>
            <span className="model-menu__muted">{effortLabel(effort)}</span>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true"/>
          </button>}
          {effectiveContext !== null && <button type="button" role="menuitem" tabIndex={-1} className="model-menu__row"
            ref={contextRow} aria-haspopup="menu" aria-expanded={contextOpen}
            aria-controls={contextOpen ? contextMenuId : undefined}
            onFocus={() => { if (effortOpen) closeSubmenu(); }}
            onPointerEnter={() => setActiveSubmenu('context')} onClick={() => openSubmenuWithFocus('context')}>
            <Gauge size={16} strokeWidth={1.75} aria-hidden="true"/>
            <span className="model-menu__name">Contexto</span>
            <span className="model-menu__muted">{formatModelContext(effectiveContext)}</span>
            <ChevronRight size={16} strokeWidth={1.75} aria-hidden="true"/>
          </button>}
          {selected && <div className={`model-menu__row model-menu__vision${selected.vision?.available ? '' : ' model-menu__vision--unavailable'}`}
            role="none" onPointerEnter={closeSubmenu}>
            <Eye size={16} strokeWidth={1.75} aria-hidden="true"/>
            <span className="model-menu__name">Visión</span>
            {selected.vision?.fromScript ? <span className="model-menu__muted">Activada por tu script</span>
              : selected.vision?.available ? <Switch checked={selected.config.visionEnabled} onChange={chooseVision}
                label="Visión" role="menuitemcheckbox" tabIndex={-1} onFocus={closeSubmenu}/>
              : <>
                <span className="model-menu__muted">Sin mmproj en la carpeta del modelo</span>
                <InfoTooltip menuItem label="Requisitos de visión" description="La visión necesita el archivo mmproj del modelo, en la misma carpeta."/>
              </>}
          </div>}
          <button type="button" role="menuitem" tabIndex={-1} className="model-menu__row"
            onFocus={closeSubmenu} onPointerEnter={closeSubmenu} onClick={() => {
              closeMenu();
              setSettingsOpen(true);
            }}>
            <SlidersHorizontal size={16} strokeWidth={1.75} aria-hidden="true"/>
            Ajustes del chat…
          </button>
        </div>
        {effortOpen && reasoning && <div className="model-menu__panel model-menu__sub"
          id={effortMenuId} role="menu" aria-label="Esfuerzo" aria-describedby={`${effortMenuId}-description`}
          tabIndex={-1} ref={submenu} style={{ left: position.submenuLeft, maxHeight: position.height }}>
          <p id={`${effortMenuId}-description`} className="model-menu__description" role="presentation">
            Más esfuerzo da respuestas más elaboradas, pero tarda más y gasta más tokens.
          </p>
          {levels.map(value => (
            <button key={value} type="button" role="menuitemradio" aria-checked={value === effort}
              tabIndex={-1} className="model-menu__row" onClick={() => {
                actions.setEffort(value);
                closeMenu();
              }}>
              <span className="model-menu__option">{effortLabel(value)}
                {value === reasoning.default && <span className="model-menu__recommended">Recomendado</span>}
              </span>
              {value === effort && <Check className="model-menu__check" size={16} strokeWidth={1.75} aria-hidden="true"/>}
            </button>
          ))}
        </div>}
        {contextOpen && selected && <div className="model-menu__panel model-menu__sub"
          id={contextMenuId} role="menu" aria-label="Contexto" aria-describedby={`${contextMenuId}-description`}
          tabIndex={-1} ref={submenu} style={{ left: position.submenuLeft, maxHeight: position.height }}>
          <p id={`${contextMenuId}-description`} className="model-menu__description" role="presentation">
            Más contexto permite conversaciones más largas, pero usa más memoria y puede hacer el modelo más lento. Cambiarlo reinicia el modelo.
            <br/>
            {recommendation?.fromScript
              ? 'Lo recomendado es el valor de tu script, ajustado a tu equipo.'
              : 'Un buen punto de partida para tu equipo.'}
          </p>
          {[
            ...(scriptContext === null ? [] : [{ override: null, size: scriptContext }]),
            ...contextOptions.map(size => ({ override: size, size })),
          ].map(({ override, size }) => {
            const isEffective = size === effectiveContext;
            const checked = isEffective && (override === null
              ? selected.config.ctxOverride == null
              : scriptContext !== size || selected.config.ctxOverride != null);
            const recommended = recommendation?.value === size && recommendation.fromScript === (override === null);
            return <div key={override ?? 'script'} className="model-menu__row model-menu__context-option" role="none">
              <button type="button" role="menuitemradio" aria-checked={checked} className="model-menu__context-choice"
                onClick={() => chooseContext(override, size)}>
                <span className="model-menu__option">
                  <span>{override === null
                    ? `Valor de tu script (${formatModelContext(size)})`
                    : formatModelContext(size)}</span>
                  {recommended && <span className="model-menu__recommended">Recomendado</span>}
                </span>
                <span className="model-menu__context-memory">{formatContextMemory(selected.kvBytesPerToken, size)}</span>
                <span className="model-menu__context-check" aria-hidden="true">
                  {isEffective && <Check className="model-menu__check" size={16} strokeWidth={1.75}/>}
                </span>
              </button>
              {size >= 65536 && <InfoTooltip label={`Uso de memoria con ${formatModelContext(size)}`} description={contextWarning}/>}
            </div>;
          })}
        </div>}
      </div>}
    </div>
    {restartChange && <RestartModelDialog name={restartChange.name} description={restartChange.description}
      onClose={() => setRestartChange(null)} onConfirm={() => {
        restartChange.apply();
        restoreRestartFocus.current = trigger.current;
        setRestartChange(null);
        closeMenu();
      }}/>}
    {settingsOpen && <ChatSettingsDialog key={state.activeChat?.id ?? 'draft'} onClose={() => {
      setSettingsOpen(false);
      trigger.current?.focus();
    }}/>}
  </>;
}
