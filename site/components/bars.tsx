import type { Chart } from "@/lib/perf";

/** One measure per chart, always from zero, with the figure next to each bar. */
export function Bars({ title, unit, rows }: Chart) {
  const top = Math.max(...rows.map(([, value]) => value));
  return (
    <figure className="bars">
      <figcaption>{title}</figcaption>
      <dl>
        {rows.map(([name, value], i) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>
              <div>
                <i
                  data-own={i === 0}
                  style={{ width: (value / top) * 100 + "%" }}
                />
              </div>
              <span>
                {value} {unit}
              </span>
            </dd>
          </div>
        ))}
      </dl>
    </figure>
  );
}
