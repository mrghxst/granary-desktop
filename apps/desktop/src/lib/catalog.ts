import { invoke, isTauri } from "@tauri-apps/api/core";
import type { CommandError } from "./silo";

/*
 * Browse/detail data. These mirror crates/silo-api/src/catalog.rs, which are lenient subsets of the Silo OpenAPI
 * schemas (snake_case on the wire, kept as-is here). Artwork URLs are presigned paths on the server; they are only
 * ever loaded through the host's `granary-img` scheme (see `artwork()`), never directly.
 */

export interface CatalogItemUserState {
  played: boolean;
  is_favorite: boolean;
  in_watchlist: boolean;
  not_interested?: boolean;
  watched_count?: number | null;
  unplayed_count?: number | null;
}

export interface WatchRollup {
  played: boolean;
  position_seconds?: number | null;
  duration_seconds?: number | null;
  is_in_progress?: boolean | null;
  last_file_id?: string | null;
  last_edition_key?: string | null;
  watched_count: number;
  unplayed_count: number;
  in_progress_count: number;
}

export interface CatalogItem {
  content_id: string;
  title: string;
  type: string;
  year?: number | null;
  overview?: string | null;
  runtime?: number | null;
  duration_seconds?: number | null;
  content_rating?: string | null;
  rating_tmdb?: number | null;
  genres: string[];
  poster_url?: string | null;
  backdrop_url?: string | null;
  logo_url?: string | null;
  series_id?: string | null;
  series_title?: string | null;
  series_poster_url?: string | null;
  season_number?: number | null;
  episode_number?: number | null;
  play_content_id?: string | null;
  position_seconds?: number | null;
  item_source?: string | null;
  /** Continue-watching cards: when the progress last changed (anchors a dismissal). */
  progress_updated_at?: string | null;
  /** Audiobook and ebook cards: up to three author names. */
  authors?: string[];
  user_state?: CatalogItemUserState | null;
  overlay_summary?: CatalogItemOverlay | null;
}

/** `AudiobookRelatedItem`: a book of the series, by the same author, or similar. */
export interface AudiobookRelatedItem {
  content_id: string;
  title: string;
  poster_url?: string | null;
  duration_seconds?: number | null;
  played?: boolean;
  progress_ratio?: number | null;
  series_index?: number | null;
  year?: number | null;
}

/** Technical badges of an item's best file (display strings, free-form upstream). */
export interface CatalogItemOverlay {
  resolution?: string | null;
  hdr?: string | null;
  audio?: string | null;
  audio_channels?: string | null;
  video_codec?: string | null;
  edition?: string | null;
  release_type?: string | null;
  multi_audio?: boolean | null;
  multi_sub?: boolean | null;
}

export interface Section {
  id: string;
  title: string;
  section_type: string;
  featured: boolean;
  items: CatalogItem[];
  has_more?: boolean | null;
  total_count: number;
}

export interface PageInfo {
  has_more: boolean;
  next_cursor?: string | null;
}

export interface CatalogPage {
  items: CatalogItem[];
  page?: PageInfo | null;
  total: number;
  total_exact: boolean;
}

export interface AudioTrack {
  codec?: string | null;
  profile?: string | null;
  channels?: number | null;
  layout?: string | null;
  language?: string | null;
  title?: string | null;
  embedded_title?: string | null;
  default: boolean;
  sample_rate?: number | null;
  bit_depth?: number | null;
  bitrate?: number | null;
}

export interface SubtitleTrack {
  index?: number | null;
  codec?: string | null;
  language?: string | null;
  title?: string | null;
  embedded_title?: string | null;
  forced: boolean;
  hearing_impaired: boolean;
  default: boolean;
  external: boolean;
}

export interface FileVersion {
  file_id: string;
  container: string;
  codec_video: string;
  codec_audio: string;
  resolution: string;
  hdr: boolean;
  duration_seconds: number;
  file_size: number;
  edition_key?: string | null;
  edition_raw?: string | null;
  effective_audio_track_index?: number | null;
  audio_tracks: AudioTrack[];
  subtitle_tracks: SubtitleTrack[];
  chapters?: Chapter[];
  marker_segments?: MarkerOccurrence[];
  trickplay_available?: boolean;
}

export interface Chapter {
  index: number;
  title: string;
  start_seconds: number;
  end_seconds: number;
  source: string;
}

export interface MarkerOccurrence {
  /** `intro`, `credits`, `recap`, `preview` (free-form upstream). */
  kind: string;
  start_seconds: number;
  end_seconds: number;
}

export interface CastCredit {
  name: string;
  character: string;
  order: number;
  person_id?: string | null;
  photo_url?: string | null;
}

export interface CrewCredit {
  name: string;
  job: string;
  person_id?: string | null;
  photo_url?: string | null;
}

/** A remote trailer or clip; only YouTube ones are shown. */
export interface ItemVideo {
  kind: string;
  name?: string | null;
  site: string;
  site_key: string;
  is_official: boolean;
  language?: string | null;
}

/** A local extra that plays like any item. */
export interface ItemExtra {
  content_id: string;
  kind: string;
  title?: string | null;
  duration_seconds?: number | null;
  still_url?: string | null;
}

export interface Person {
  id: string;
  name: string;
  bio?: string | null;
  birth_date?: string | null;
  death_date?: string | null;
  birthplace?: string | null;
  photo_url?: string | null;
}

export interface CollectionCard {
  id: string;
  title: string;
  item_count: number;
  poster_url?: string | null;
}

/** A personal collection (`PersonalCollection`): the profile's own or one shared with it. */
export interface PersonalCollection {
  id: string;
  name: string;
  description: string;
  item_count: number;
  poster_url: string;
  creator_profile_id: string;
}

export interface ServerCollectionLibrary {
  library_id: string;
  library_name: string;
  collections: CollectionCard[];
}

export interface CollectionsOverview {
  mine: PersonalCollection[];
  shared: PersonalCollection[];
  server: ServerCollectionLibrary[];
}

/** A box set of a library with its movies, in collection order (`CatalogBoxSetDetail`). */
export interface BoxSet {
  id: string;
  library_id: string;
  title: string;
  overview?: string | null;
  poster_url?: string | null;
  backdrop_url?: string | null;
  first_year?: number | null;
  last_year?: number | null;
  movie_count: number;
  played_count: number;
  items: CatalogItem[];
}

/** One entry of the profile's notification inbox (`NotificationItem`). */
export interface NotificationItem {
  id: string;
  /** `episode.available`, `request.approved`, `request.declined`, `request.fulfilled`; the set is open. */
  type: string;
  created_at: string;
  /** `null` while unread. */
  read_at?: string | null;
  series_id?: string | null;
  series_title?: string | null;
  episode_id?: string | null;
  episode_title?: string | null;
  season_number?: number | null;
  episode_number?: number | null;
  poster_url?: string | null;
  /** Event-specific data; its keys depend on the type (`title`, `media_type`, `reason`, …). */
  reason_flags?: Record<string, unknown> | null;
}

export interface NotificationList {
  items: NotificationItem[];
  /** What "mark all read" takes: everything up to the newest entry of this read. */
  read_cutoff: string;
}

/** Whether the viewer can request titles (`FeatureStatus`). */
export interface RequestFeatureStatus {
  /** `available`, `disabled`, `not_configured` or `unsupported`. */
  state: string;
  allowed: boolean;
  requests_enabled: boolean;
}

/** What the viewer can do with a title, and the active request if there is one (`RequestMediaState`). */
export interface RequestMediaState {
  requestable: boolean;
  requested_by_viewer: boolean;
  reason?: string | null;
  request_id?: string | null;
  /** `pending`, `approved` or `processing`, when a request is active. */
  state?: string | null;
}

/** A movie or series of the request provider with its state on this server (`RequestMediaResult`). */
export interface RequestMediaResult {
  tmdb_id: number;
  /** `movie` or `series`. */
  media_type: string;
  title: string;
  year?: number | null;
  overview?: string | null;
  /** TMDB image path (`/abc.jpg`). */
  poster_path?: string | null;
  backdrop_path?: string | null;
  /** `missing` or `available` in this server's catalog. */
  availability: string;
  library_content_id?: string | null;
  request: RequestMediaState;
}

export interface RequestMediaPage {
  page: number;
  total_pages: number;
  results: RequestMediaResult[];
}

/** One row of titles to request (`DiscoverSection`). */
export interface RequestDiscoverSection {
  key: string;
  title: string;
  results: RequestMediaResult[];
}

/** A request for a movie or series (`MediaRequest`). */
export interface TitleRequest {
  id: string;
  tmdb_id: number;
  media_type: string;
  title: string;
  year?: number | null;
  poster_path?: string | null;
  /** `pending`, `approved`, `processing`, `partially_available`, `available`, `declined`, `cancelled`, `failed`. */
  state: string;
  outcome: string;
  outcome_reason?: string | null;
  created_at: string;
  library_content_id?: string | null;
  seasons: number[];
  download?: { phase: string; percent?: number | null } | null;
}

/** The `createRequest` body; members that are not known are left out. */
export interface TitleRequestCreate {
  media_type: string;
  tmdb_id: number;
  title: string;
  year?: number;
  overview?: string;
  poster_path?: string;
  backdrop_path?: string;
}

/** One row of the "For You" page, or one row in full (`RecommendationRow`). */
export interface RecommendationRow {
  /** `cluster`, `similar_users_liked`, `popular`, `recently_added`, `top_rated`, `genre_sampler`. */
  type: string;
  /** Display label, as the server words it. */
  title: string;
  /** Section kind of the row's own page; absent when it has none. */
  kind?: string | null;
  key?: string | null;
  items: CatalogItem[];
}

/** The profile's taste summary (`TasteProfile`); empty until the server has computed one. */
export interface TasteProfile {
  top_genres: string[];
  favorite_directors: string[];
}

/** Which titles the calendar lists (`getCalendar` `filter`). */
export type CalendarFilter = "following" | "trending" | "everything";

/** One airing or release on the calendar (`CalendarEvent`). */
export interface CalendarEvent {
  content_id: string;
  /** `movie`, `episode` or `season_premiere`. */
  type: string;
  /** The movie or series title. */
  title: string;
  episode_title?: string | null;
  series_id?: string | null;
  season_number?: number | null;
  episode_number?: number | null;
  air_date: string;
  /** Wall-clock time in the network's zone, `HH:MM`. */
  air_time?: string | null;
  /** The airing as an instant, when the server knows it. */
  air_at?: string | null;
  local_air_date: string;
  poster_url?: string | null;
  watched: boolean;
  /** `series_premiere`, `season_premiere`, `finale`; on a movie `digital` or `physical`. */
  badges: string[];
}

/** One local day with its events in airing order (`CalendarDay`). */
export interface CalendarDay {
  date: string;
  items: CalendarEvent[];
}

export interface CatalogItemCollection {
  items: CatalogItem[];
  page?: PageInfo | null;
}

export type HomeSurface = "continue_watching" | "next_up";

/** `ProfileSectionSetting`: one home row as the profile sees it, hidden ones included. */
export interface HomeRowSetting {
  id: string;
  section_type: string;
  title: string;
  default_title: string;
  featured: boolean;
  item_limit: number;
  hidden: boolean;
  is_custom: boolean;
  customized: boolean;
  position: number;
  config?: unknown;
}

/** `SectionOverride`: one saved customisation of the home page. */
export interface HomeRowOverride {
  id: string;
  section_id: string;
  position: number | null;
  hidden: boolean;
  removed: boolean;
  section_type: string;
  title: string;
  featured: boolean | null;
  item_limit: number | null;
  config?: unknown;
  is_user_added: boolean;
  user_section_type: string;
  user_title: string;
  user_config?: unknown;
}

/** `SectionOverrideWrite`: members not set are left out (the server refuses `null`). */
export interface HomeRowOverrideWrite {
  id: string;
  section_id?: string;
  position?: number;
  hidden?: boolean;
  removed?: boolean;
  section_type?: string;
  title?: string;
  featured?: boolean;
  item_limit?: number;
  config?: unknown;
  is_user_added?: boolean;
  user_section_type?: string;
  user_title?: string;
  user_config?: unknown;
}

/** `SubtitleProviderStatus` / `SubtitleAIStatus`. */
export interface SubtitleFeatureStatus {
  state: string;
  allowed: boolean;
  enabled: boolean;
  providers: string[];
}

export interface SubtitleFeatures {
  search: SubtitleFeatureStatus;
  translate: SubtitleFeatureStatus;
}

export interface SubtitleSearchResult {
  id: string;
  provider: string;
  language: string;
  release_name: string;
  format: string;
  score: number;
  downloads: number;
  hearing_impaired: boolean;
  upload_date?: string | null;
}

export interface SubtitleSearchResults {
  results: SubtitleSearchResult[];
  warnings: string[];
}

export interface StoredSubtitle {
  id: string;
  media_file_id: string;
  provider: string;
  language: string;
  format: string;
  release_name: string;
  hearing_impaired: boolean;
}

export interface SubtitleAiJob {
  id: string;
  kind: string;
  status: string;
  progress: number;
  progress_message: string;
  error_message?: string | null;
  result_subtitle_id?: string | null;
  target_language: string;
}

/** `EffectiveSubtitleAppearance`: JSON documents, empty when unset. */
export type MarkerKind = "intro" | "recap" | "credits" | "preview";

/** `MarkerSegment`: both bounds absent while unset. */
export interface MarkerSegment {
  start_seconds?: number;
  end_seconds?: number;
  source?: string;
  provider?: string;
}

/** `FileMarkers` (`getItemMarkers`). */
export interface FileMarkers {
  file_id: string;
  intro: MarkerSegment;
  recap: MarkerSegment;
  credits: MarkerSegment;
  preview: MarkerSegment;
  marker_segments: { kind: string; start_seconds: number; end_seconds: number }[];
}

export interface MarkerRange {
  start_seconds: number;
  end_seconds: number;
}

export interface SubtitleAppearanceSetting {
  effective_value: string;
  global_value: string;
  device_value?: string;
  has_device_override: boolean;
}

export interface HomeRows {
  rows: HomeRowSetting[];
  overrides: HomeRowOverride[];
}

export interface HomeDismissal {
  surface: HomeSurface;
  item_id: string;
  series_id?: string | null;
  progress_updated_at?: string | null;
}

export type UserFlag = "favorite" | "watchlist" | "watched" | "not_interested";

export interface CatalogRating {
  source: string;
  name: string;
  display: string;
  score: number;
}

export interface CatalogItemDetail {
  /** Authors and publisher of an ebook. */
  ebook?: { authors: { name: string; person_id?: string | null }[]; publisher?: string | null } | null;
  /** The chapters of a manga series; each chapter is an ebook item. */
  manga?: {
    chapters: {
      content_id: string;
      title: string;
      chapter_index?: number | null;
      volume?: string | null;
      read: boolean;
      progress?: number | null;
    }[];
  } | null;
  /** Authors, narrators and length of an audiobook. */
  audiobook?: {
    authors: { name: string; person_id?: string | null; photo_url?: string | null }[];
    narrators: { name: string; person_id?: string | null; photo_url?: string | null }[];
    total_duration_seconds?: number | null;
    publisher?: string | null;
    series?: { name?: string | null; entries: AudiobookRelatedItem[] } | null;
    related?: { also_by_author: AudiobookRelatedItem[]; similar: AudiobookRelatedItem[] } | null;
    other_narrations?: { content_id: string; title: string; narrators: string[]; year?: number | null }[];
  } | null;
  /** Theme tunes of the title, when the server has any; `owner_id` is the item they are granted for. */
  themes?: { owner_id: string; items: { id: string }[] } | null;
  content_id: string;
  title: string;
  type: string;
  original_title?: string | null;
  tagline?: string | null;
  overview?: string | null;
  year?: number | null;
  release_date?: string | null;
  runtime?: number | null;
  content_rating?: string | null;
  genres: string[];
  studios: string[];
  ratings: CatalogRating[];
  cast: CastCredit[];
  crew: CrewCredit[];
  poster_url?: string | null;
  backdrop_url?: string | null;
  logo_url?: string | null;
  series_id?: string | null;
  series_title?: string | null;
  season_number?: number | null;
  episode_number?: number | null;
  season_count?: number | null;
  episode_count?: number | null;
  play_content_id?: string | null;
  play_season_number?: number | null;
  user_data?: WatchRollup | null;
  user_state?: CatalogItemUserState | null;
  versions: FileVersion[];
  videos?: ItemVideo[];
  extras?: ItemExtra[];
  user_rating?: number | null;
  overlay_summary?: CatalogItemOverlay | null;
}

export interface Season {
  content_id: string;
  title: string;
  season_number: number;
  episode_count: number;
  is_specials?: boolean | null;
  overview?: string | null;
  poster_url?: string | null;
  play_content_id?: string | null;
  user_data?: WatchRollup | null;
}

export interface Episode {
  content_id: string;
  title: string;
  season_number: number;
  episode_number: number;
  runtime: number;
  air_date?: string | null;
  overview?: string | null;
  still_url?: string | null;
  user_data?: WatchRollup | null;
}

export interface WatchDetail {
  content_id: string;
  title: string;
  type: string;
  series_id?: string | null;
  series_title?: string | null;
  backdrop_url?: string | null;
  season_number?: number | null;
  episode_number?: number | null;
  versions: FileVersion[];
  user_data?: WatchRollup | null;
  effective_subtitle_language?: string | null;
  effective_subtitle_mode?: string | null;
  effective_show_forced_subtitles?: boolean | null;
  effective_subtitle_track_signature?: WatchSubtitleSignature | null;
  effective_version_edition_key?: string | null;
}

/** The subtitle track the profile last chose on an item (OAS `WatchSubtitleSignature`). */
export interface WatchSubtitleSignature {
  codec?: string | null;
  forced: boolean;
  hearing_impaired: boolean;
  label?: string | null;
  language?: string | null;
  source?: string | null;
}

export interface CatalogQuery {
  libraryId?: string;
  q?: string;
  type?: string;
  sort?: string;
  cursor?: string;
  limit?: number;
  source?: "query" | "person" | "favorites" | "watchlist" | "history" | "user_collection" | "library_collection";
  personId?: string;
  collectionId?: string;
  namePrefix?: string;
  genre?: string;
  yearMin?: number;
  yearMax?: number;
  /** Extra filter rules (combined with "all"); the host allowlists fields and operators. */
  rules?: FilterRule[];
}

export interface FilterRule {
  field: string;
  op: "is" | "gte" | "in_last";
  value: string | number | boolean;
}

/** Facets of `GET /api/v2/catalog/filters` that Granary offers. */
export interface CatalogFilters {
  genres: string[];
  content_ratings: string[];
  studios: string[];
  networks: string[];
  countries: string[];
  original_languages: string[];
}

/** What the native player needs to start (Phase 6 plays it; the browser video-element path does not exist). */
export interface PlayRequest {
  serverId: string;
  itemId: string;
  fileId: string;
  startSeconds: number;
  /** Position in the version's `audio_tracks`. */
  audioIndex: number | null;
  /** `SubtitleTrack.index` of the chosen subtitle, or null for off. */
  subtitleIndex: number | null;
  /** For the Windows media flyout. */
  title?: string;
  subtitle?: string;
  /** Previous/next episode exist (media keys). */
  hasPrevious?: boolean;
  hasNext?: boolean;
  /** `quality_preference`: `auto`, a resolution or a rung label. */
  quality?: string;
  /** `playback.max_bitrate_kbps`. */
  maxBitrateKbps?: number | null;
  /** `playback.buffering_quality_mode` is `never`. */
  ignoreLearnedLimit?: boolean;
  /** The next part or an episode of the same series: speed, zoom, aspect and hidden subtitles stay. */
  keepAdjustments?: boolean;
}

const noHost = (): Error & CommandError => Object.assign(new Error("not running inside Granary"), { code: "no_host" });

function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  if (!isTauri()) return Promise.reject(noHost());
  return invoke<T>(cmd, args);
}

export const catalog = {
  homeSections: (serverId: string) => call<Section[]>("home_sections", { serverId }),
  browse: (serverId: string, query: CatalogQuery) => call<CatalogPage>("catalog_browse", { serverId, query }),
  item: (serverId: string, itemId: string) => call<CatalogItemDetail>("catalog_item", { serverId, itemId }),
  seasons: (serverId: string, seriesId: string) => call<Season[]>("series_seasons", { serverId, seriesId }),
  episodes: (serverId: string, seriesId: string, season: number) =>
    call<Episode[]>("season_episodes", { serverId, seriesId, season }),
  watch: (serverId: string, itemId: string) => call<WatchDetail>("watch_state", { serverId, itemId }),
  play: (request: PlayRequest) => call<null>("player_play", { request }),
  setFlag: (serverId: string, itemId: string, flag: UserFlag, on: boolean) =>
    call<null>("catalog_set_flag", { serverId, itemId, flag, on }),
  /** Hide a card from Continue Watching or Next Up until it is played again. */
  dismiss: (serverId: string, dismissal: HomeDismissal) => call<null>("home_dismiss", { serverId, dismissal }),
  /** Mark artwork references as worth keeping (Continue Watching / Next Up) when the artwork cache evicts. */
  artworkKeep: (serverId: string, references: string[]) => call<null>("artwork_keep", { serverId, references }),
  /** [bytes used, limit] of the artwork cache. */
  artworkCacheInfo: () => call<[number, number]>("artwork_cache_info", {}),
  artworkCacheClear: () => call<null>("artwork_cache_clear", {}),
  setRating: (serverId: string, itemId: string, rating: number | null) =>
    call<null>("catalog_set_rating", { serverId, itemId, rating }),
  person: (serverId: string, personId: string) => call<Person>("person_get", { serverId, personId }),
  librarySections: (serverId: string, libraryId: string) =>
    call<Section[]>("library_sections", { serverId, libraryId }),
  libraryCollections: (serverId: string, libraryId: string) =>
    call<CollectionCard[]>("library_collections", { serverId, libraryId }),
  collectionItems: (serverId: string, libraryId: string, collectionId: string, cursor: string | null) =>
    call<CatalogItemCollection>("collection_items", { serverId, libraryId, collectionId, cursor }),
  collections: (serverId: string) => call<CollectionsOverview>("collections_overview", { serverId }),
  collection: (serverId: string, collectionId: string) =>
    call<PersonalCollection>("collection_get", { serverId, collectionId }),
  boxSet: (serverId: string, libraryId: string, boxSetId: string) =>
    call<BoxSet>("box_set_get", { serverId, libraryId, boxSetId }),
  itemBoxSet: (serverId: string, itemId: string) => call<BoxSet | null>("item_box_set", { serverId, itemId }),
  /** A theme tune as encoded audio bytes (mp3, AAC, FLAC, …), fetched by the host. */
  themeAudio: (serverId: string, ownerId: string, themeId: string) =>
    call<ArrayBuffer>("theme_audio", { serverId, ownerId, themeId }),
  subtitleFeatures: (serverId: string) => call<SubtitleFeatures>("subtitle_features", { serverId }),
  subtitleSearch: (serverId: string, mediaFileId: string, languages: string[]) =>
    call<SubtitleSearchResults>("subtitle_search", { serverId, mediaFileId, languages }),
  subtitleDownload: (serverId: string, mediaFileId: string, r: SubtitleSearchResult) =>
    call<StoredSubtitle>("subtitle_download", {
      serverId,
      download: {
        media_file_id: mediaFileId,
        provider: r.provider,
        subtitle_id: r.id,
        language: r.language,
        release_name: r.release_name,
        score: r.score,
        hearing_impaired: r.hearing_impaired,
      },
    }),
  subtitleTranslate: (
    serverId: string,
    t: {
      media_file_id: string;
      source_index: number;
      source_language: string;
      target_language: string;
      start_position: number;
    },
  ) => call<SubtitleAiJob>("subtitle_translate", { serverId, translate: t }),
  subtitleAiJob: (serverId: string, jobId: string) => call<SubtitleAiJob>("subtitle_ai_job", { serverId, jobId }),
  subtitleAppearance: (serverId: string) => call<SubtitleAppearanceSetting>("subtitle_appearance", { serverId }),
  subtitleAppearanceSet: (serverId: string, value: string) =>
    call<SubtitleAppearanceSetting>("subtitle_appearance_set", { serverId, value }),
  subtitleAppearanceReset: (serverId: string) => call<null>("subtitle_appearance_reset", { serverId }),
  itemMarkers: (serverId: string, itemId: string) => call<FileMarkers>("item_markers", { serverId, itemId }),
  itemMarkersSave: (
    serverId: string,
    itemId: string,
    set: Partial<Record<MarkerKind, MarkerRange>>,
    clear: MarkerKind[],
  ) => call<FileMarkers>("item_markers_save", { serverId, itemId, set, clear }),
  markersEditable: (serverId: string) => call<boolean>("markers_editable", { serverId }),
  titleProgress: (serverId: string, contentId: string, positionSeconds: number, durationSeconds: number) =>
    call<null>("title_progress", { serverId, contentId, positionSeconds, durationSeconds }),
  homeRows: (serverId: string) => call<HomeRows>("home_rows", { serverId }),
  homeRowsSave: (serverId: string, overrides: HomeRowOverrideWrite[]) =>
    call<null>("home_rows_save", { serverId, overrides }),
  homeRowsReset: (serverId: string) => call<null>("home_rows_reset", { serverId }),
  notifications: (serverId: string) => call<NotificationList>("notifications_list", { serverId }),
  notificationsUnread: (serverId: string) => call<number>("notifications_unread", { serverId }),
  notificationRead: (serverId: string, notificationId: string) =>
    call<null>("notification_read", { serverId, notificationId }),
  notificationsReadAll: (serverId: string, through: string) =>
    call<null>("notifications_read_all", { serverId, through }),
  requestStatus: (serverId: string) => call<RequestFeatureStatus>("request_status", { serverId }),
  requestDiscover: (serverId: string) => call<RequestDiscoverSection[]>("request_discover", { serverId }),
  requestSearch: (serverId: string, q: string) => call<RequestMediaPage>("request_search", { serverId, q }),
  requestList: (serverId: string) => call<TitleRequest[]>("request_list", { serverId }),
  requestCreate: (serverId: string, request: TitleRequestCreate) =>
    call<TitleRequest>("request_create", { serverId, request }),
  requestCancel: (serverId: string, requestId: string) => call<TitleRequest>("request_cancel", { serverId, requestId }),
  /** The profile's recommendation rows that have cards. */
  discover: (serverId: string) => call<RecommendationRow[]>("recommendations_discover", { serverId }),
  recommendationSection: (serverId: string, kind: string, key: string | null) =>
    call<RecommendationRow>("recommendations_section", { serverId, kind, key }),
  tasteProfile: (serverId: string) => call<TasteProfile>("taste_profile", { serverId }),
  /** The days between two local days (`YYYY-MM-DD`, at most 31 apart) that have airings or releases. */
  calendar: (serverId: string, start: string, end: string, filter: CalendarFilter, timezone: string) =>
    call<CalendarDay[]>("calendar_week", { serverId, start, end, filter, timezone }),
  similar: (serverId: string, itemId: string) => call<CatalogItem[]>("catalog_similar", { serverId, itemId }),
  filters: (serverId: string, libraryId: string) => call<CatalogFilters>("catalog_filters", { serverId, libraryId }),
};

/** YouTube thumbnail for a trailer, fetched through the host like any artwork (public HTTPS host). */
export function trailerThumb(serverId: string, video: ItemVideo): string | undefined {
  return artwork(serverId, `https://i.ytimg.com/vi/${encodeURIComponent(video.site_key)}/hqdefault.jpg`);
}

/** Image URL for a server artwork reference, served by the host's `granary-img` scheme (WebView2 form). */
export function artwork(serverId: string, url: string | null | undefined): string | undefined {
  if (!url) return undefined;
  return `http://granary-img.localhost/${encodeURIComponent(serverId)}?u=${encodeURIComponent(url)}`;
}
