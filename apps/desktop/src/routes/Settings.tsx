import { useEffect, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Link, useParams } from "react-router";
import { ArtworkCache, PreviewSources } from "../components/PreviewSettings";
import { Alert } from "../components/ui";
import { errorMessage } from "../lib/errors";
import {
  BITRATE_PRESETS,
  QUALITY_KEYS,
  cachedQuality,
  formatKbps,
  quality,
  type PlaybackConnection,
  type QualitySettings,
} from "../lib/quality";
import {
  DEFAULT_MONITOR,
  gpuInfo,
  listAudioDevices,
  listMonitors,
  useSettings,
  type AudioDevice,
  type GpuInfo,
  type MonitorSettings,
  type MonitorView,
  type Settings as SettingsModel,
} from "../lib/settings";

function Section({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-1 rounded-xl border border-border bg-card p-5">
      <h2 id={id} className="mb-2 text-lg font-semibold">
        {title}
      </h2>
      {children}
    </section>
  );
}

function RowLabel({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 py-3 first-of-type:border-t-0">
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">{label}</p>
        {hint ? <p className="text-xs text-muted-foreground">{hint}</p> : null}
      </div>
      {children}
    </div>
  );
}

function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <RowLabel label={label} {...(hint ? { hint } : {})}>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        onClick={() => {
          onChange(!checked);
        }}
        className={`relative h-6 w-11 shrink-0 rounded-full transition focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring motion-reduce:transition-none ${
          checked ? "bg-primary" : "bg-surface-raised ring-1 ring-muted-foreground ring-inset"
        }`}
      >
        <span
          className={`absolute top-0.5 size-5 rounded-full transition motion-reduce:transition-none ${
            checked ? "left-[1.375rem] bg-primary-foreground" : "left-0.5 bg-muted-foreground"
          }`}
        />
      </button>
    </RowLabel>
  );
}

function Choice<T extends string>({
  label,
  hint,
  value,
  options,
  onChange,
}: {
  label: string;
  hint?: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
}) {
  return (
    <RowLabel label={label} {...(hint ? { hint } : {})}>
      <select
        aria-label={label}
        value={value}
        onChange={(e) => {
          onChange(e.target.value as T);
        }}
        className="rounded-lg border border-border bg-background px-3 py-2 text-sm focus:border-ring focus:outline-none"
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </RowLabel>
  );
}

/** Optional number with an automatic default; committed on blur/Enter, empty = automatic (null). */
function NumberField({
  label,
  hint,
  value,
  min,
  max,
  step,
  onCommit,
}: {
  label: string;
  hint: string;
  value: number | null;
  min: number;
  max: number;
  step: number;
  onCommit: (v: number | null) => void;
}) {
  const commit = (raw: string) => {
    const text = raw.trim();
    if (text === "") {
      if (value !== null) onCommit(null);
      return;
    }
    const n = Number(text.replace(",", "."));
    if (Number.isFinite(n) && n >= min && n <= max && n !== value) onCommit(n);
  };
  return (
    <RowLabel label={label} hint={hint}>
      <input
        key={String(value)}
        type="number"
        inputMode="decimal"
        min={min}
        max={max}
        step={step}
        aria-label={label}
        defaultValue={value ?? ""}
        onBlur={(e) => {
          commit(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit(e.currentTarget.value);
        }}
        className="w-28 rounded-lg border border-border bg-background px-3 py-2 text-right text-sm tabular-nums focus:border-ring focus:outline-none"
      />
    </RowLabel>
  );
}

/** Monitors and audio devices from the host (empty outside the app). */
function useOutputs() {
  const [monitors, setMonitors] = useState<MonitorView[] | null>(null);
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [gpu, setGpu] = useState<GpuInfo | null>(null);
  useEffect(() => {
    let alive = true;
    listMonitors()
      .then((m) => {
        if (alive) setMonitors(m);
      })
      .catch(() => {
        if (alive) setMonitors([]);
      });
    listAudioDevices()
      .then((d) => {
        if (alive) setDevices(d);
      })
      .catch(() => {
        /* no devices: only "Windows default" is offered */
      });
    gpuInfo()
      .then((g) => {
        if (alive) setGpu(g);
      })
      .catch(() => {
        /* unknown GPU: no video processing options */
      });
    return () => {
      alive = false;
    };
  }, []);
  return { monitors, devices, gpu };
}

const CODECS = ["ac3", "eac3", "dts", "dts-hd", "truehd"] as const;

/** A select whose value this computer may override, with a way back to the profile's value. */
function QualitySelect({
  label,
  hint,
  value,
  options,
  overridden,
  disabled,
  onChange,
  onReset,
}: {
  label: string;
  hint: string;
  value: string;
  options: { value: string; label: string }[];
  overridden: boolean;
  disabled: boolean;
  onChange: (v: string) => void;
  onReset: () => void;
}) {
  const { t } = useTranslation();
  return (
    <RowLabel label={label} hint={hint}>
      <div className="flex items-center gap-2">
        {overridden ? (
          <button
            type="button"
            disabled={disabled}
            className="rounded-lg px-2 py-1 text-xs text-muted-foreground hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
            title={t("quality.settings.useProfileHint")}
            onClick={onReset}
          >
            {t("quality.settings.useProfile")}
          </button>
        ) : null}
        <select
          aria-label={label}
          value={value}
          disabled={disabled}
          onChange={(e) => {
            onChange(e.target.value);
          }}
          className="rounded-lg border border-border bg-background px-3 py-2 text-sm focus:border-ring focus:outline-none disabled:opacity-60"
        >
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      </div>
    </RowLabel>
  );
}

/**
 * Streaming quality for the signed-in profile on this computer (ADR-0014): the default quality, a bitrate cap, what
 * happens when playback keeps buffering, and the limit this connection learned. Stored on the server at
 * `profile_device` scope, so another computer of the same profile keeps its own.
 */
function StreamingQuality({ serverId }: { serverId: string }) {
  const { t, i18n } = useTranslation();
  const [q, setQ] = useState<QualitySettings>(() => cachedQuality(serverId));
  const [conn, setConn] = useState<PlaybackConnection | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let alive = true;
    quality
      .settings(serverId)
      .then((v) => {
        if (alive) setQ(v);
      })
      .catch((e: unknown) => {
        if (alive) setError(e);
      });
    quality
      .connection(serverId)
      .then((c) => {
        if (alive) setConn(c);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [serverId]);
  const run = (op: Promise<QualitySettings>) => {
    setBusy(true);
    setError(null);
    op.then(setQ)
      .catch((e: unknown) => {
        setError(e);
      })
      .finally(() => {
        setBusy(false);
      });
  };
  const overridden = (key: string) => q.deviceOverrides.includes(key);
  const limit = conn?.learned_limit ?? null;
  const date = (iso: string) => {
    const d = new Date(iso);
    return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(i18n.language, { day: "numeric", month: "short" });
  };
  const bitrate = q.maxBitrateKbps === null ? "none" : String(q.maxBitrateKbps);
  const bitrateOptions = [
    { value: "none", label: t("quality.settings.noLimit") },
    ...BITRATE_PRESETS.map((k) => ({ value: String(k), label: formatKbps(k) })),
  ];
  if (q.maxBitrateKbps !== null && !BITRATE_PRESETS.includes(q.maxBitrateKbps)) {
    bitrateOptions.push({ value: bitrate, label: formatKbps(q.maxBitrateKbps) });
  }
  return (
    <Section id="s-streaming" title={t("quality.settings.title")}>
      <p className="-mt-1 mb-1 text-xs text-muted-foreground">{t("quality.settings.intro")}</p>
      {error ? <Alert>{errorMessage(t, error)}</Alert> : null}
      <QualitySelect
        label={t("quality.settings.preferred")}
        hint={t("quality.settings.preferredHint")}
        value={q.preferredQuality}
        disabled={busy}
        overridden={overridden(QUALITY_KEYS.preferred)}
        options={[
          { value: "auto", label: t("quality.auto") },
          { value: "2160p", label: "4K (2160p)" },
          { value: "1080p", label: "1080p" },
          { value: "720p", label: "720p" },
          { value: "480p", label: "480p" },
        ]}
        onChange={(v) => {
          run(quality.set(serverId, QUALITY_KEYS.preferred, v));
        }}
        onReset={() => {
          run(quality.reset(serverId, QUALITY_KEYS.preferred));
        }}
      />
      <QualitySelect
        label={t("quality.settings.maxBitrate")}
        hint={t("quality.settings.maxBitrateHint")}
        value={bitrate}
        disabled={busy}
        overridden={overridden(QUALITY_KEYS.maxBitrate)}
        options={bitrateOptions}
        onChange={(v) => {
          run(quality.set(serverId, QUALITY_KEYS.maxBitrate, v === "none" ? null : Number(v)));
        }}
        onReset={() => {
          run(quality.reset(serverId, QUALITY_KEYS.maxBitrate));
        }}
      />
      {q.bufferingMode !== null ? (
        <QualitySelect
          label={t("quality.settings.buffering")}
          hint={t(`quality.settings.bufferingHint.${q.bufferingMode}`)}
          value={q.bufferingMode}
          disabled={busy}
          overridden={overridden(QUALITY_KEYS.buffering)}
          options={[
            { value: "always", label: t("quality.settings.bufferingMode.always") },
            { value: "ask", label: t("quality.settings.bufferingMode.ask") },
            { value: "never", label: t("quality.settings.bufferingMode.never") },
          ]}
          onChange={(v) => {
            run(quality.set(serverId, QUALITY_KEYS.buffering, v));
          }}
          onReset={() => {
            run(quality.reset(serverId, QUALITY_KEYS.buffering));
          }}
        />
      ) : null}
      {conn ? (
        <RowLabel
          label={t("quality.settings.connection")}
          hint={
            conn.auto_budget_kbps
              ? t("quality.settings.budget", { rate: formatKbps(conn.auto_budget_kbps) })
              : t("quality.settings.noBudget")
          }
        >
          <div className="flex items-center gap-3 text-sm">
            <span className={limit ? "text-amber-500" : "text-muted-foreground"}>
              {limit
                ? t("quality.settings.learned", { rate: formatKbps(limit.kbps), date: date(limit.observed_at) })
                : t("quality.settings.noLearned")}
            </span>
            {limit ? (
              <button
                type="button"
                className="rounded-lg bg-secondary px-3 py-1.5 text-sm font-medium hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-ring"
                onClick={() => {
                  quality
                    .resetLearnedLimit(serverId)
                    .then(() => quality.connection(serverId))
                    .then(setConn)
                    .catch((e: unknown) => {
                      setError(e);
                    });
                }}
              >
                {t("quality.settings.resetLearned")}
              </button>
            ) : null}
          </div>
        </RowLabel>
      ) : null}
    </Section>
  );
}

export function Settings() {
  const { t } = useTranslation();
  const { serverId } = useParams();
  const { settings: s, update, error } = useSettings();
  const { monitors, devices, gpu } = useOutputs();
  const vsr = gpu?.vendor === "intel" || (gpu?.vendor === "nvidia" && gpu.rtxVsr);
  if (!s) return <p className="text-muted-foreground">{t("status.loading")}</p>;
  const set = (patch: (draft: SettingsModel) => SettingsModel) => void update(patch(s));
  const setMonitor = (m: MonitorView, patch: Partial<MonitorSettings>) => {
    set((d) => {
      const prev = d.display.monitors[m.key] ?? DEFAULT_MONITOR;
      return {
        ...d,
        display: { ...d.display, monitors: { ...d.display.monitors, [m.key]: { ...prev, ...patch, name: m.name } } },
      };
    });
  };
  const deviceOptions = [
    { value: "auto", label: t("settings.audioDeviceAuto") },
    ...devices.filter((d) => d.name !== "auto").map((d) => ({ value: d.name, label: d.description || d.name })),
  ];
  if (!deviceOptions.some((o) => o.value === s.audio.device)) {
    deviceOptions.push({ value: s.audio.device, label: s.audio.device });
  }

  return (
    <div className="flex max-w-3xl flex-col gap-6">
      <h1 className="text-3xl font-semibold tracking-tight">{t("settings.title")}</h1>
      {error ? <Alert>{errorMessage(t, error)}</Alert> : null}

      <Section id="s-general" title={t("settings.general")}>
        <Choice
          label={t("settings.language")}
          value={s.language}
          onChange={(language) => {
            set((d) => ({ ...d, language }));
          }}
          options={[
            { value: "system", label: t("settings.languageSystem") },
            { value: "en", label: "English" },
            { value: "de", label: "Deutsch" },
          ]}
        />
        <Choice
          label={t("settings.theme")}
          hint={t("settings.themeHint")}
          value={s.theme}
          onChange={(theme) => {
            set((d) => ({ ...d, theme }));
          }}
          options={[
            { value: "midnight-cinema", label: t("settings.themeDefault") },
            { value: "true-black", label: t("settings.themeBlack") },
          ]}
        />
        <Toggle
          label={t("settings.posterTags")}
          hint={t("settings.posterTagsHint")}
          checked={s.posterTags}
          onChange={(posterTags) => {
            set((d) => ({ ...d, posterTags }));
          }}
        />
        <Toggle
          label={t("settings.themeMusic")}
          hint={t("settings.themeMusicHint")}
          checked={s.themeMusic}
          onChange={(themeMusic) => {
            set((d) => ({ ...d, themeMusic }));
          }}
        />
        {s.themeMusic ? (
          <Toggle
            label={t("settings.themeMusicLoop")}
            hint={t("settings.themeMusicLoopHint")}
            checked={s.themeMusicLoop}
            onChange={(themeMusicLoop) => {
              set((d) => ({ ...d, themeMusicLoop }));
            }}
          />
        ) : null}
        <Toggle
          label={t("settings.autoUpdate")}
          hint={t("settings.autoUpdateHint")}
          checked={s.autoUpdate}
          onChange={(autoUpdate) => {
            set((d) => ({ ...d, autoUpdate }));
          }}
        />
      </Section>

      <Section id="s-servers" title={t("settings.servers")}>
        <RowLabel label={t("settings.serversHint")}>
          <Link
            to="/"
            className="rounded-lg bg-secondary px-4 py-2 text-sm font-medium hover:bg-surface-hover focus-visible:outline-2 focus-visible:outline-ring"
          >
            {t("settings.manageServers")}
          </Link>
        </RowLabel>
        <ArtworkCache />
      </Section>

      {serverId ? <StreamingQuality serverId={serverId} /> : null}

      <Section id="s-player" title={t("settings.player")}>
        <Choice
          label={t("settings.hwdec")}
          hint={t("settings.hwdecHint")}
          value={s.player.hwdec}
          onChange={(hwdec) => {
            set((d) => ({ ...d, player: { ...d.player, hwdec } }));
          }}
          options={[
            { value: "auto-safe", label: t("settings.hwdecAuto") },
            { value: "auto-copy-safe", label: t("settings.hwdecCopy") },
            { value: "no", label: t("settings.hwdecOff") },
          ]}
        />
        <Choice
          label={t("settings.renderQuality")}
          hint={t(gpu?.uma ? "settings.renderQualityHintIntegrated" : "settings.renderQualityHint")}
          value={s.player.renderQuality}
          onChange={(renderQuality) => {
            set((d) => ({ ...d, player: { ...d.player, renderQuality } }));
          }}
          options={[
            { value: "auto", label: t("settings.renderAuto") },
            { value: "fast", label: t("settings.renderFast") },
            { value: "balanced", label: t("settings.renderBalanced") },
            { value: "high", label: t("settings.renderHigh") },
            { value: "max", label: t("settings.renderMax") },
          ]}
        />
        {vsr ? (
          <Toggle
            label={t(gpu.vendor === "nvidia" ? "settings.superResolutionNvidia" : "settings.superResolutionIntel")}
            hint={t("settings.superResolutionHint")}
            checked={s.player.superResolution}
            onChange={(superResolution) => {
              set((d) => ({ ...d, player: { ...d.player, superResolution } }));
            }}
          />
        ) : null}
        {gpu?.rtxHdr ? (
          <Toggle
            label={t("settings.rtxHdr")}
            hint={t("settings.rtxHdrHint")}
            checked={s.player.rtxHdr}
            onChange={(rtxHdr) => {
              set((d) => ({ ...d, player: { ...d.player, rtxHdr } }));
            }}
          />
        ) : null}
        <Toggle
          label={t("settings.dolbyVision")}
          hint={t("settings.dolbyVisionHint")}
          checked={s.player.dolbyVision}
          onChange={(dolbyVision) => {
            set((d) => ({ ...d, player: { ...d.player, dolbyVision } }));
          }}
        />
        <Toggle
          label={t("settings.autoplayNext")}
          checked={s.player.autoplayNext}
          onChange={(autoplayNext) => {
            set((d) => ({ ...d, player: { ...d.player, autoplayNext } }));
          }}
        />
        {s.player.autoplayNext ? (
          <Choice
            label={t("settings.stillWatching")}
            hint={t("settings.stillWatchingHint")}
            value={String(s.player.stillWatchingAfter)}
            options={[0, 1, 2, 3, 4, 5, 6, 8, 10, 15, 20].map((n) => ({
              value: String(n),
              label: n === 0 ? t("settings.stillWatchingNever") : t("settings.stillWatchingCount", { count: n }),
            }))}
            onChange={(v) => {
              set((d) => ({ ...d, player: { ...d.player, stillWatchingAfter: Number(v) } }));
            }}
          />
        ) : null}
        <Toggle
          label={t("settings.seekPreviews")}
          hint={t("settings.seekPreviewsHint")}
          checked={s.player.seekPreviews}
          onChange={(seekPreviews) => {
            set((d) => ({ ...d, player: { ...d.player, seekPreviews } }));
          }}
        />
        <PreviewSources
          sources={s.player.previewSources}
          disabled={!s.player.seekPreviews}
          onChange={(previewSources) => {
            set((d) => ({ ...d, player: { ...d.player, previewSources } }));
          }}
        />
        {s.player.seekPreviews ? (
          <Toggle
            label={t("settings.ambientLetterbox")}
            hint={t("settings.ambientLetterboxHint")}
            checked={s.player.ambientLetterbox}
            onChange={(ambientLetterbox) => {
              set((d) => ({ ...d, player: { ...d.player, ambientLetterbox } }));
            }}
          />
        ) : null}
        <Choice
          label={t("settings.seekStep")}
          value={String(s.player.seekStep) as "5" | "10" | "15" | "30"}
          onChange={(v) => {
            set((d) => ({ ...d, player: { ...d.player, seekStep: Number(v) } }));
          }}
          options={(["5", "10", "15", "30"] as const).map((v) => ({
            value: v,
            label: t("settings.seconds", { count: Number(v) }),
          }))}
        />
      </Section>

      <Section id="s-display" title={t("settings.display")}>
        <Choice
          label={t("settings.hdrMode")}
          hint={t("settings.hdrModeHint")}
          value={s.display.hdrMode}
          onChange={(hdrMode) => {
            set((d) => ({ ...d, display: { ...d.display, hdrMode } }));
          }}
          options={[
            { value: "off", label: t("settings.hdrOff") },
            { value: "content", label: t("settings.hdrContent") },
            { value: "always", label: t("settings.hdrAlways") },
          ]}
        />
        <Choice
          label={t("settings.refresh")}
          hint={t("settings.refreshHint")}
          value={s.display.refresh}
          onChange={(refresh) => {
            set((d) => ({ ...d, display: { ...d.display, refresh } }));
          }}
          options={[
            { value: "auto", label: t("settings.refreshAuto") },
            { value: "match", label: t("settings.refreshMatch") },
            { value: "never", label: t("settings.refreshNever") },
          ]}
        />
        <h3 className="mt-4 text-sm font-semibold">{t("settings.monitors")}</h3>
        <p className="text-xs text-muted-foreground">{t("settings.monitorsHint")}</p>
        {monitors === null ? (
          <p className="py-2 text-sm text-muted-foreground">{t("status.loading")}</p>
        ) : monitors.length === 0 ? (
          <p className="py-2 text-sm text-muted-foreground">{t("settings.monitorNone")}</p>
        ) : (
          monitors.map((m) => {
            const prefs = s.display.monitors[m.key] ?? DEFAULT_MONITOR;
            return (
              <fieldset key={m.key} className="mt-3 rounded-lg border border-border/60 px-4 py-2">
                <legend className="px-1 text-sm font-medium">
                  {m.name || m.key}
                  {m.current ? (
                    <span className="ml-2 text-xs text-primary">({t("settings.monitorCurrent")})</span>
                  ) : null}
                </legend>
                <p className="text-xs text-muted-foreground">
                  {t("settings.monitorFacts", {
                    refresh: m.refreshHz.toFixed(m.refreshHz % 1 === 0 ? 0 : 3),
                    peak: Math.round(m.peakNits),
                    white: Math.round(m.sdrWhiteNits),
                    hdr: m.hdrSupported
                      ? m.hdrEnabled
                        ? t("settings.monitorHdrOn")
                        : t("settings.monitorHdrOff")
                      : t("settings.monitorNoHdr"),
                  })}
                </p>
                <Toggle
                  label={t("settings.vrr")}
                  hint={t("settings.vrrHint")}
                  checked={prefs.vrr}
                  onChange={(vrr) => {
                    setMonitor(m, { vrr });
                  }}
                />
                <Choice
                  label={t("settings.refresh")}
                  value={prefs.refresh}
                  onChange={(refresh) => {
                    setMonitor(m, { refresh });
                  }}
                  options={[
                    { value: "default", label: t("settings.refreshDefault") },
                    { value: "auto", label: t("settings.refreshAuto") },
                    { value: "match", label: t("settings.refreshMatch") },
                    { value: "never", label: t("settings.refreshNever") },
                  ]}
                />
                {m.hdrSupported ? (
                  <>
                    <NumberField
                      label={t("settings.peakNits")}
                      hint={t("settings.overrideHint", { value: Math.round(m.peakNits) })}
                      value={prefs.peakNits}
                      min={80}
                      max={10000}
                      step={10}
                      onCommit={(peakNits) => {
                        setMonitor(m, { peakNits });
                      }}
                    />
                    <NumberField
                      label={t("settings.blackNits")}
                      hint={t("settings.overrideHint", { value: m.blackNits.toFixed(4) })}
                      value={prefs.blackNits}
                      min={0}
                      max={5}
                      step={0.0001}
                      onCommit={(blackNits) => {
                        setMonitor(m, { blackNits });
                      }}
                    />
                  </>
                ) : null}
              </fieldset>
            );
          })
        )}
      </Section>

      <Section id="s-audio" title={t("settings.audio")}>
        <p className="text-xs text-muted-foreground">{t("settings.audioLiveHint")}</p>
        <Choice
          label={t("settings.audioDevice")}
          value={s.audio.device}
          onChange={(device) => {
            set((d) => ({ ...d, audio: { ...d.audio, device } }));
          }}
          options={deviceOptions}
        />
        <Choice
          label={t("settings.channels")}
          value={s.audio.channels}
          onChange={(channels) => {
            set((d) => ({ ...d, audio: { ...d.audio, channels } }));
          }}
          options={[
            { value: "auto", label: t("settings.channelsAuto") },
            { value: "stereo", label: t("settings.channelsStereo") },
            { value: "5.1", label: "5.1" },
            { value: "7.1", label: "7.1" },
          ]}
        />
        <Toggle
          label={t("settings.normalizeDownmix")}
          hint={t("settings.normalizeDownmixHint")}
          checked={s.audio.normalizeDownmix}
          onChange={(normalizeDownmix) => {
            set((d) => ({ ...d, audio: { ...d.audio, normalizeDownmix } }));
          }}
        />
        <Toggle
          label={t("settings.passthrough")}
          hint={t("settings.passthroughHint")}
          checked={s.audio.passthrough}
          onChange={(passthrough) => {
            set((d) => ({ ...d, audio: { ...d.audio, passthrough } }));
          }}
        />
        {s.audio.passthrough ? (
          <fieldset className="flex flex-wrap gap-4 py-2">
            <legend className="sr-only">{t("settings.passthroughCodecs")}</legend>
            {CODECS.map((c) => (
              <label key={c} className="flex items-center gap-2 text-sm">
                <input
                  type="checkbox"
                  checked={s.audio.passthroughCodecs.includes(c)}
                  onChange={(e) => {
                    const on = e.target.checked;
                    set((d) => ({
                      ...d,
                      audio: {
                        ...d.audio,
                        passthroughCodecs: on
                          ? [...d.audio.passthroughCodecs, c]
                          : d.audio.passthroughCodecs.filter((x) => x !== c),
                      },
                    }));
                  }}
                />
                {c.toUpperCase()}
              </label>
            ))}
          </fieldset>
        ) : null}
        <Toggle
          label={t("settings.exclusive")}
          hint={t("settings.exclusiveHint")}
          checked={s.audio.exclusive}
          onChange={(exclusive) => {
            set((d) => ({ ...d, audio: { ...d.audio, exclusive } }));
          }}
        />
      </Section>

      <Section id="s-subtitles" title={t("settings.subtitles")}>
        <RowLabel label={t("settings.subScale")}>
          <input
            type="range"
            min={0.5}
            max={2}
            step={0.1}
            aria-label={t("settings.subScale")}
            value={s.subtitles.scale}
            onChange={(e) => {
              const scale = Number(e.target.value);
              set((d) => ({ ...d, subtitles: { ...d.subtitles, scale } }));
            }}
            className="w-48 accent-primary"
          />
          <span className="w-12 text-right text-sm tabular-nums">{s.subtitles.scale.toFixed(1)}×</span>
        </RowLabel>
        <Toggle
          label={t("settings.preferSdh")}
          checked={s.subtitles.preferSdh}
          onChange={(preferSdh) => {
            set((d) => ({ ...d, subtitles: { ...d.subtitles, preferSdh } }));
          }}
        />
      </Section>

      <p className="text-xs text-muted-foreground">{t("settings.about")}</p>
    </div>
  );
}
