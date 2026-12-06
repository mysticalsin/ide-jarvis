import { CARD_TEMPLATES, cardTemplate } from "./templates";

interface CardTemplateFieldsProps {
  selected: string | null;
  onSelect: (machine: string) => void;
}

export function CardTemplateFields({ selected, onSelect }: CardTemplateFieldsProps) {
  const current = selected ? cardTemplate(selected) : null;
  return (
    <fieldset className="template-picker" data-template-picker="">
      <legend>Card templates</legend>
      <p data-template-mock="MOCK">
        MOCK. This does not write a factory ticket. Capture still lands in Ideas. The factory state is not
        applied.
      </p>
      <div className="template-choices" role="radiogroup" aria-label="Factory ticket shape">
        {CARD_TEMPLATES.map((template) => (
          <label key={template.machine} data-template-machine={template.machine}>
            <input
              type="radio"
              name="card-template"
              value={template.machine}
              checked={selected === template.machine}
              onChange={() => onSelect(template.machine)}
            />
            <span>{template.title}</span>
            <span className="muted" data-template-initial={template.initial}>
              {template.initial}
            </span>
            <span
              className="muted"
              data-template-lane={template.lane}
              data-template-lane-label={template.laneLabel}
            >
              {template.laneLabel}
            </span>
          </label>
        ))}
      </div>
      {current ? (
        <p data-template-selected={current.machine} data-template-preview="">
          {current.summary} {current.machine} starts at {current.initial}, board lane {current.laneLabel}. This
          capture still lands in Ideas.
        </p>
      ) : (
        <p data-template-selected="">No template. A plain idea.</p>
      )}
    </fieldset>
  );
}
