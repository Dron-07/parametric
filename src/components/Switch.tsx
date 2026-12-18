import type { ComponentPropsWithoutRef } from 'react';
import './Switch.css';
type SwitchProps = Pick<ComponentPropsWithoutRef<'button'>, 'tabIndex' | 'role' | 'onFocus'> & {
  checked: boolean;
  onChange(next: boolean): void;
  disabled?: boolean;
  label: string;
};

export function Switch({ checked, onChange, disabled, label, tabIndex, role = 'switch', onFocus }: SwitchProps) {
  return <button type="button" className="switch" role={role} aria-label={label} aria-checked={checked}
    disabled={disabled} tabIndex={tabIndex} onFocus={onFocus} onClick={() => onChange(!checked)}><span/></button>;
}
