import { shortModelName } from '../lib/modelName';
import type { ModelInfo } from '../lib/types';
import { ContextRing } from './ContextRing';
import { ModelMenu } from './ModelMenu';
import './ComposerFooter.css';

interface ComposerFooterProps {
  model: ModelInfo | undefined;
  hasRunningModel: boolean;
  contextTokens: number | undefined;
}

export function ComposerFooter({ model, hasRunningModel, contextTokens }: ComposerFooterProps) {
  const displayModel = hasRunningModel ? model : undefined;

  return (
    <div className="composer-footer">
      <ModelMenu renderTrigger={(props, effortText) => (
        <button {...props} className="composer-footer__model" title={displayModel?.name}>
          <span className={displayModel ? 'composer-footer__name' : 'composer-footer__placeholder'}>
            {displayModel ? shortModelName(displayModel.name) : 'Elige un modelo'}
          </span>
          {displayModel && effortText && <span className="composer-footer__effort">{effortText}</span>}
        </button>
      )}/>
      <ContextRing contextTokens={contextTokens} ctxSize={model?.status === 'on' ? model.ctxSize : null}/>
    </div>
  );
}
