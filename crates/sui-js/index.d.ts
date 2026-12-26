export type BindingValue = string | number | boolean;
export type PointerAction =
  | "down"
  | "up"
  | "move"
  | "scroll"
  | "enter"
  | "leave"
  | "cancel";
export type KeyState = "pressed" | "released";
export type InteropTier = "cpuUpload" | "sharedTexture" | "sharedRenderTarget";
export type ImageFit = "fill" | "contain" | "cover" | "none";
export type Axis = "horizontal" | "vertical";
export type ScrollAxes = Axis | "both";
export type SurfaceRole = "window" | "sidebar" | "panel" | "titlebar" | "field";
export type SurfaceBorder = "none" | "all" | "top" | "right" | "bottom" | "left";
export type SurfaceElevation = "none" | "small" | "medium" | "large";
export type SemanticTone =
  | "neutral"
  | "accent"
  | "info"
  | "success"
  | "warning"
  | "danger";
export type IconGlyph =
  | "add"
  | "remove"
  | "check"
  | "chevron-down"
  | "chevron-up"
  | "chevron-left"
  | "chevron-right"
  | "close"
  | "maximize"
  | "restore"
  | "fit-view"
  | "actual-size"
  | "more-horizontal"
  | "more-vertical"
  | "search"
  | "undo"
  | "redo"
  | "brush"
  | "eraser"
  | "paint-bucket"
  | "hand"
  | "lock"
  | "unlock"
  | "trash"
  | "download"
  | "sparkles"
  | "chat"
  | "history"
  | "folder"
  | "file"
  | "link"
  | "send"
  | "alert"
  | "storage"
  | "audio-lines"
  | "mic"
  | "mic-off"
  | "camera"
  | "camera-off"
  | "video"
  | "video-off"
  | "phone"
  | "phone-off"
  | "monitor"
  | "screen-share"
  | "blocks"
  | "palette"
  | "type"
  | "languages"
  | "file-code"
  | "newspaper"
  | "sun"
  | "layout-dashboard"
  | "move"
  | "pen-tool"
  | "workflow";
export type NativeBackend =
  | "cpu"
  | "wgpu"
  | "webgpu"
  | "d3d12"
  | "metal"
  | "vulkan"
  | "opengl"
  | "unknown";
export type FontStyle = "normal" | "italic" | "oblique";
export type FontStretch =
  | "ultraCondensed"
  | "extraCondensed"
  | "condensed"
  | "semiCondensed"
  | "normal"
  | "semiExpanded"
  | "expanded"
  | "extraExpanded"
  | "ultraExpanded";
export type SemanticsRole =
  | "window"
  | "root"
  | "genericContainer"
  | "separator"
  | "list"
  | "listItem"
  | "tree"
  | "table"
  | "splitter"
  | "breadcrumb"
  | "tabBar"
  | "tabs"
  | "button"
  | "link"
  | "checkbox"
  | "switch"
  | "radioButton"
  | "radioGroup"
  | "menu"
  | "menuItem"
  | "contextMenu"
  | "tooltip"
  | "dialog"
  | "popover"
  | "slider"
  | "progressBar"
  | "busyIndicator"
  | "text"
  | "textInput"
  | "spinBox"
  | "comboBox"
  | "image"
  | "colorSwatch"
  | "colorPicker"
  | "canvas"
  | "scrollView";
export type ToggleState = "checked" | "unchecked" | "mixed";

export interface RichAttachmentOptions {
  mediaType?: string;
  source?: string;
  sizeBytes?: string;
  description?: string;
}

export interface RichExtensionOptions {
  summary?: string;
  body?: string;
  status?: "neutral" | "pending" | "running" | "success" | "warning" | "error";
  initiallyExpanded?: boolean;
  metadata?: Record<string, string>;
}

/**
 * Changes to one kind of text of a rich document. `color` is a `Color` or the
 * name of a theme color, such as `"accent"` or `"textSecondary"`, which
 * follows the theme. What is left out stays as the preset has it.
 */
export interface RichTextStyle {
  color?: Color | string;
  fontSize?: number;
  lineHeight?: number;
  font?: FontHandle;
  weight?: number;
  style?: FontStyle;
}

/** Changes to the headings of one level, and the space above them. */
export interface RichHeadingStyle extends RichTextStyle {
  spaceAbove?: number;
}

/** Changes to what an inline span changes of the text around it. */
export interface RichSpanStyle {
  color?: Color | string;
  weight?: number;
  style?: FontStyle;
}

/**
 * The typography and spacing of a rich document view: a preset (`"article"`
 * by default) and the parts of it that differ. `headings` lists the levels
 * from the first; a `null` entry leaves its level as the preset has it.
 */
export interface RichDocumentStyle {
  preset?: "article" | "compact";
  body?: RichTextStyle;
  headings?: (RichHeadingStyle | null | undefined)[];
  quote?: RichTextStyle;
  code?: RichTextStyle;
  listMarker?: RichTextStyle;
  strong?: RichSpanStyle;
  emphasis?: RichSpanStyle;
  link?: RichSpanStyle;
  inlineCode?: RichSpanStyle;
  tableHeader?: RichSpanStyle;
  blockGap?: number;
  tableColumnGap?: number;
  tableRowInset?: number;
}

export interface NotificationOptions {
  duration?: number;
  persistent?: boolean;
  urgency?: "polite" | "assertive";
  tone?: SemanticTone | string;
  icon?: IconGlyph | string;
}

export class Point {
  constructor(x: number, y: number);
  x: number;
  y: number;
  /** Whether `other` is a Point with the same coordinates. */
  equals(other: unknown): boolean;
  toString(): string;
}

export class Modifiers {
  constructor(shift?: boolean, control?: boolean, alt?: boolean, meta?: boolean);
  shift: boolean;
  control: boolean;
  alt: boolean;
  meta: boolean;
}

export class Event {
  static rawMouseMotion(delta: Point, modifiers?: Modifiers): Event;
  static pointer(
    kind: PointerAction,
    position: Point,
    pointerId?: string,
    delta?: Point,
    button?: string,
    buttons?: number,
    pointerKind?: "mouse" | "touch" | "pen" | "unknown",
    isPrimary?: boolean,
    modifiers?: Modifiers
  ): Event;
  static scroll(
    position: Point,
    delta: Point,
    mode?: "pixels" | "lines",
    pointerId?: string,
    modifiers?: Modifiers
  ): Event;
  static keyboard(
    key: string,
    state?: KeyState,
    code?: string,
    text?: string,
    repeat?: boolean,
    isComposing?: boolean,
    modifiers?: Modifiers
  ): Event;
  static ime(kind: string, text?: string, cursorStart?: number, cursorEnd?: number): Event;
  static window(
    kind: string,
    value?: boolean,
    size?: Size,
    scaleFactor?: number,
    rawDpi?: number,
    suggestedSize?: Size,
    position?: Point
  ): Event;
  static custom(kind: string, payload?: string): Event;
  readonly kind: string;
  readonly action?: string;
  readonly pointerId?: string;
  readonly position?: Point;
  readonly delta?: Point;
  readonly scrollMode?: string;
  readonly button?: string;
  readonly buttons?: number;
  readonly modifiers?: Modifiers;
  readonly deviceKind?: string;
  readonly isPrimary?: boolean;
  readonly key?: string;
  readonly code?: string;
  readonly text?: string;
  readonly state?: string;
  readonly repeat?: boolean;
  readonly isComposing?: boolean;
  readonly customKind?: string;
  readonly payload?: string;
  readonly cursorStart?: number;
  readonly cursorEnd?: number;
  readonly value?: boolean;
  readonly size?: Size;
  readonly scaleFactor?: number;
  readonly rawDpi?: number;
  readonly suggestedSize?: Size;
  readonly filePath?: string;
}

export class EventContext {
  readonly windowId: string;
  readonly widgetId: string;
  readonly bounds: Rect;
  readonly currentTime: number;
  readonly phase: "capture" | "target" | "bubble";
  readonly focused: boolean;
  readonly clipboardText?: string;
  setHandled(): void;
  requestFocus(): void;
  clearFocus(): void;
  requestMeasure(): void;
  requestArrange(): void;
  requestPaint(rect?: Rect): void;
  requestSemantics(): void;
  requestAnimationFrame(): void;
  capturePointer(pointerId: string): void;
  releasePointer(pointerId: string): void;
  setClipboardText(text: string): void;
}

export class Size {
  constructor(width: number, height: number);
  width: number;
  height: number;
  /** Whether `other` is a Size with the same dimensions. */
  equals(other: unknown): boolean;
  toString(): string;
}

export class Rect {
  constructor(x: number, y: number, width: number, height: number);
  x: number;
  y: number;
  width: number;
  height: number;
  readonly origin: Point;
  readonly size: Size;
  /** Whether `other` is a Rect with the same position and size. */
  equals(other: unknown): boolean;
  toString(): string;
}

export class Path {
  constructor();
  static rect(rect: Rect): Path;
  static circle(center: Point, radius: number): Path;
  static roundedRect(rect: Rect, radius: number): Path;
  static arc(center: Point, radius: number, startAngle: number, sweepAngle: number): Path;
  readonly bounds: Rect;
  readonly elementCount: number;
  isEmpty(): boolean;
}

export class PathBuilder {
  constructor();
  moveTo(point: Point): void;
  lineTo(point: Point): void;
  quadTo(ctrl: Point, to: Point): void;
  cubicTo(ctrl1: Point, ctrl2: Point, to: Point): void;
  close(): void;
  pushRect(rect: Rect): void;
  pushCircle(center: Point, radius: number): void;
  pushRoundedRect(rect: Rect, radius: number): void;
  pushArc(center: Point, radius: number, startAngle: number, sweepAngle: number): void;
  build(): Path;
}

export class Transform {
  constructor(xx: number, yx: number, xy: number, yy: number, dx: number, dy: number);
  static identity(): Transform;
  static translation(x: number, y: number): Transform;
  static scale(x: number, y: number): Transform;
  static rotation(radians: number): Transform;
  then(next: Transform): Transform;
  xx: number;
  yx: number;
  xy: number;
  yy: number;
  dx: number;
  dy: number;
}

export class Color {
  constructor(red: number, green: number, blue: number, alpha?: number);
  static rgba(red: number, green: number, blue: number, alpha?: number): Color;
  static black(): Color;
  static white(): Color;
  red: number;
  green: number;
  blue: number;
  alpha: number;
  /** Whether `other` is a Color with the same channels. */
  equals(other: unknown): boolean;
  toString(): string;
}

export type AnimationValueKind =
  | "scalar"
  | "point"
  | "vector"
  | "size"
  | "rect"
  | "color"
  | "transform";

export class AnimationValue {
  static scalar(value: number): AnimationValue;
  static point(value: Point): AnimationValue;
  static vector(value: Point): AnimationValue;
  static size(value: Size): AnimationValue;
  static rect(value: Rect): AnimationValue;
  static color(value: Color): AnimationValue;
  static transform(value: Transform): AnimationValue;
  readonly kind: AnimationValueKind;
  readonly scalarValue?: number;
  readonly pointValue?: Point;
  readonly vectorValue?: Point;
  readonly sizeValue?: Size;
  readonly rectValue?: Rect;
  readonly colorValue?: Color;
  readonly transformValue?: Transform;
}

export interface TransitionOptions {
  startTime?: number;
  easing?: string;
}

export class Transition {
  constructor(
    start: AnimationValue,
    end: AnimationValue,
    duration: number,
    options?: TransitionOptions
  );
  progress(time: number): number;
  sample(time: number): AnimationValue;
  isComplete(time: number): boolean;
}

export interface SpringOptions {
  stiffness?: number;
  damping?: number;
}

export class Spring {
  constructor(value: number, options?: SpringOptions);
  step(target: number, deltaSeconds: number): number;
  readonly value: number;
  readonly velocity: number;
  readonly stiffness: number;
  readonly damping: number;
}

export interface AnimatedValueOptions {
  duration?: number;
  easing?: string;
}

export class AnimatedValue {
  constructor(initial: AnimationValue, options?: AnimatedValueOptions);
  setDuration(seconds: number): void;
  setEasing(easing: string): void;
  setTarget(target: AnimationValue): void;
  setTargetAfter(target: AnimationValue, delay: number): void;
  jumpTo(value: AnimationValue): void;
  tick(deltaSeconds: number): boolean;
  readonly value: AnimationValue;
  readonly target: AnimationValue;
  readonly isAnimating: boolean;
}

export interface KeyframeOptions {
  easing?: string;
}

export class Keyframe {
  constructor(time: number, value: AnimationValue, options?: KeyframeOptions);
  readonly time: number;
  readonly value: AnimationValue;
}

export class AnimationTrack {
  constructor(target: string, property: string);
  addKeyframe(keyframe: Keyframe): void;
  setEnabled(enabled: boolean): void;
  sample(time: number): AnimationValue | undefined;
  readonly target: string;
  readonly property: string;
  readonly keyframeCount: number;
}

export class AnimationClip {
  constructor(id: string, startTime: number, duration: number);
  addTrack(track: AnimationTrack): void;
  setEnabled(enabled: boolean): void;
  readonly id: string;
  readonly startTime: number;
  readonly duration: number;
  readonly trackCount: number;
}

export class AnimationSample {
  readonly clipId: string;
  readonly target: string;
  readonly property: string;
  readonly time: number;
  readonly value: AnimationValue;
}

export class AnimationMarker {
  readonly name: string;
  readonly time: number;
}

export interface StaggerOptions {
  origin?: "first" | "last" | "center" | string;
  maxDelay?: number;
}

export class Stagger {
  constructor(interval: number, options?: StaggerOptions);
  delay(index: number, count: number): number;
  readonly interval: number;
}

export class AnimationTimeline {
  constructor(duration: number);
  addClip(clip: AnimationClip): void;
  addMarker(name: string, time: number): void;
  sample(time: number): AnimationSample[];
  readonly duration: number;
  readonly clipCount: number;
  readonly markers: AnimationMarker[];
}

export class AnimationPlayer {
  constructor(timeline: AnimationTimeline);
  play(): void;
  pause(): void;
  stop(): void;
  seek(time: number): void;
  setRepeat(repeat: boolean): void;
  setLoopMode(mode: "once" | "repeat" | "ping-pong"): void;
  setStartDelay(seconds: number): void;
  setLoopDelay(seconds: number): void;
  setPlaybackRate(rate: number): void;
  sample(): AnimationSample[];
  tick(deltaSeconds: number): AnimationSample[];
  readonly playhead: number;
  readonly isPlaying: boolean;
  readonly loopMode: "once" | "repeat" | "ping-pong";
  readonly passedMarkers: AnimationMarker[];
}

export class AnimationDocument {
  constructor(name: string, timeline: AnimationTimeline);
  static parse(input: string): AnimationDocument;
  readonly name: string;
  readonly timeline: AnimationTimeline;
  toDocumentFormat(): string;
}

export class AnimationEditor {
  constructor(document: AnimationDocument);
  readonly document: AnimationDocument;
  setPlayhead(time: number): void;
  setZoom(zoom: number): void;
  setScroll(scroll: number): void;
  setSnapping(enabled?: boolean, interval?: number): void;
  addKeyframe(clipIndex: number, trackIndex: number, keyframe: Keyframe): boolean;
  updateKeyframeEasing(
    clipIndex: number,
    trackIndex: number,
    keyframeIndex: number,
    easing: string
  ): boolean;
  removeKeyframe(clipIndex: number, trackIndex: number, keyframeIndex: number): boolean;
  addMarker(name: string, time: number): boolean;
  moveMarker(index: number, time: number): boolean;
  renameMarker(index: number, name: string): boolean;
  removeMarker(index: number): boolean;
  undo(): boolean;
  redo(): boolean;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly playhead: number;
  readonly zoom: number;
  readonly scroll: number;
}

export type ShadowPlacement = "behind" | "outside" | "inside";

export class Shadow {
  /**
   * `blur` is the CSS blur radius. `placement` is `"behind"` (the default),
   * `"outside"` for a glow that leaves the box clear, or `"inside"` for an
   * inset shadow.
   */
  constructor(
    offsetX: number,
    offsetY: number,
    blur: number,
    spread: number,
    color: Color,
    placement?: ShadowPlacement,
  );
  readonly offsetX: number;
  readonly offsetY: number;
  readonly blur: number;
  readonly spread: number;
  readonly color: Color;
  readonly placement: ShadowPlacement;
}

export class Constraints {
  constructor(min: Size, max: Size);
  readonly min: Size;
  readonly max: Size;
  clamp(size: Size): Size;
  loosen(): Constraints;
}

export class Paint {
  readonly bounds: Rect;
  readonly commandCount: number;
  clear(color: Color): void;
  fillRect(rect: Rect, color: Color): void;
  strokeRect(rect: Rect, color: Color, width?: number): void;
  fillPath(path: Path, color: Color): void;
  strokePath(path: Path, color: Color, width?: number): void;
  fillRoundedRect(rect: Rect, color: Color, radius?: number): void;
  drawShadow(rect: Rect, shadow: Shadow, radius?: number): void;
  fillRoundedRectWithShadow(rect: Rect, color: Color, shadow: Shadow, radius?: number): void;
  fillBounds(color: Color): void;
  drawText(
    rect: Rect,
    text: string,
    color?: Color,
    fontSize?: number,
    lineHeight?: number,
    font?: FontHandle,
    weight?: number,
    style?: FontStyle,
    stretch?: FontStretch
  ): void;
  drawShaderRect(rect: Rect, shader: Shader): void;
  rgbaImage(slot: number, width: number, height: number, pixels: Uint8Array): ImageHandle;
  drawImage(rect: Rect, image: ImageHandle): void;
  drawImageQuad(points: [Point, Point, Point, Point], image: ImageHandle): void;
  pushClipRect(rect: Rect): void;
  pushClipPath(path: Path): void;
  popClip(): void;
  pushTransform(transform: Transform): void;
  popTransform(): void;
}

export class Semantics {
  readonly bounds: Rect;
  readonly focused: boolean;
  readonly childCount: number;
  node(
    role?: SemanticsRole,
    name?: string,
    value?: string | number | boolean,
    description?: string,
    bounds?: Rect,
    disabled?: boolean,
    checked?: ToggleState,
    selected?: boolean,
    expanded?: boolean,
    busy?: boolean,
    minValue?: number,
    maxValue?: number
  ): void;
  child(index: number): boolean;
}

export class FontHandle {
  constructor(id: string);
  readonly id: string;
  /**
   * The registered font's family name, when the font names one; `null` for
   * handles made from an id.
   */
  readonly family: string | null;
}






export class ImageHandle {
  constructor(id: string);
  static local(slot: number): ImageHandle;
  readonly id: string;
  readonly localSlot?: number;
}

export class Shader {
  /** Build and validate a trusted WGSL fragment program. */
  static wgsl(source: string, uniforms?: Record<string, number | readonly number[]>, textures?: Record<string, ImageHandle>): Shader;
  static colorWheel(): Shader;
  static hueBar(): Shader;
  static saturationValuePlane(hue: number, maxValue?: number, colorSpace?: string): Shader;
  static saturationBar(hue: number, value: number, colorSpace?: string): Shader;
  static valueBar(hue: number, saturation: number, maxValue?: number, colorSpace?: string): Shader;
  static alphaBar(color: Color): Shader;
  static rgbChannelBar(color: Color, channel: number, maxValue?: number): Shader;
}

export interface WidgetCallbacks {
  name?: string;
  measure?(constraints: Constraints): Size;
  measureWithChildren?(constraints: Constraints, childSizes: Size[]): Size;
  arrange?(bounds: Rect, childSizes: Size[]): Rect[];
  event?(event: Event, context: EventContext): boolean | void;
  paint?(paint: Paint): void;
  semantics?(semantics: Semantics): void;
}

export class Widget {
  constructor(callbacks: WidgetCallbacks, children?: Widget[]);
  /** Apply an affine transform about the widget's top left to painting and input. */
  transformed(transform: Transform): Widget;
  /** Test the displayed area of the subtree before routing a pointer. */
  withHitTest(accepts: (bounds: Rect, point: Point) => boolean): Widget;
  /** Supply the geometry of a warp drawn by a shader, in logical coordinates. */
  withCoordinateMap(
    toInput: (bounds: Rect, point: Point) => readonly [number, number],
    toOutput: (bounds: Rect, point: Point) => readonly [number, number],
  ): Widget;
}

/** Options for listeners that an `AbortSignal` can stop. */
export interface ListenOptions {
  signal?: AbortSignal;
}

declare const stateBrand: unique symbol;

/** A scalar shared by widgets, callbacks and derived state. */
export class State<T = BindingValue> {
  // Infer mutable primitives (e.g. number for 0) before checking the scalar
  // constraint. The second overload also accepts generic BindingValue inputs.
  constructor(value: T, ...check: [T] extends [BindingValue] ? [] : never);
  constructor(value: T & BindingValue);
  readonly [stateBrand]: true;
  get(): T;
  set: (value: T & BindingValue) => void;
  /** Apply a synchronous updater to the current value in UI write order. */
  update(updater: (value: T) => T & BindingValue): void;
  /** A derived state; `selector` must be synchronous. */
  select<U extends BindingValue>(selector: (value: T) => U): State<U>;
  /** Call `callback` with each new value until unsubscribed or aborted. */
  watch(
    callback: (value: T) => void | Promise<void>,
    options?: ListenOptions
  ): StateSubscription;
  /** Resolve with the next value the state changes to. */
  changed(options?: ListenOptions): Promise<T>;
  /** Iterate over the state's changes until the loop exits or is aborted. */
  changes(options?: ListenOptions): AsyncGenerator<T, void, undefined>;
  readonly text: string;
}

/** A widget may write any T to this state, including a value it has never held. */
type WritableState<T extends BindingValue> = Pick<State, typeof stateBrand> & {
  set: (value: T) => void;
};

type ReadableState = Pick<State, typeof stateBrand | "get">;

// Virtual table keys retain the string or numeric representation of the current value.
type TableSelectionState = State<string> | State<number> | WritableState<string | number>;

export class StateSubscription implements Disposable {
  unsubscribe(): boolean;
  [Symbol.dispose](): void;
}

/** A listener registration returned by `App.on`. */
export class Subscription implements Disposable {
  /** Stop listening. Returns `false` when already unsubscribed. */
  unsubscribe(): boolean;
  readonly active: boolean;
  [Symbol.dispose](): void;
}

export type ThemePreset =
  | "light"
  | "dark"
  | "neutral"
  | "neutral-dark"
  | "high-contrast"
  | "oled";

export class Theme {
  constructor(preset?: ThemePreset);
  static light(): Theme;
  static dark(): Theme;
  static neutral(): Theme;
  static neutralDark(): Theme;
  static highContrast(): Theme;
  static oled(): Theme;
  setPreset(preset: ThemePreset): void;
  setAccent(color: Color): void;
  setControlSize(size: "small" | "medium" | "large"): void;
  color(name: string): Color;
  setColor(name: string, color: Color): void;
  number(name: string): number;
  setNumber(name: string, value: number): void;
  readonly accent: Color;
}

export class Window {
  constructor(title: string);
  root(widget: Widget): this;
  setInitialSize(size: Size): this;
  setInitialPosition(position: Point): this;
  setIconSvg(svg: Uint8Array): this;
  removeIcon(): this;
}

export interface RenderOptions {
  feathering?: boolean;
  featherWidth?: number;
  opticalTextAlignment?: boolean;
  /** Remap the glyph mask independently of blending. Defaults to linear. */
  textCoverage?: "linear" | "perceptual";
  /** Blend in linear light by default. Use srgb for browser-style SDR text. */
  textCompositing?: "linear" | "srgb";
  useSystemTextSmoothing?: boolean;
  outputColorPrimaries?: "auto" | "srgb" | "display-p3";
  dynamicRange?: "auto" | "sdr" | "hdr";
  toneMapping?: "auto" | "clamp" | "reinhard";
  colorManagement?: "auto" | "force-sdr" | "prefer-wide-gamut" | "prefer-hdr";
  sdrContentBrightnessNits?: number;
  useSystemSdrBrightness?: boolean;
}

export interface RunOptions {
  /**
   * Runs once the windows exist. If it throws or rejects, the app exits and
   * `run()` rejects with the error.
   */
  onReady?(ui: UiHandle): void | Promise<void>;
  /** Exit the app when the signal aborts. */
  signal?: AbortSignal;
  /**
   * Browser only: the canvas to draw the first window on, or its element id.
   * Defaults to the element with id `sui-main-canvas`.
   */
  canvas?: HTMLCanvasElement | string;
}

export class App {
  constructor();
  window(window: Window): this;
  configureRendering(options: RenderOptions): this;
  setTheme(theme: Theme): this;
  /** Listen for messages that `UiHandle.emit` sends. */
  on(
    name: string,
    listener: (payload: BindingValue) => void | Promise<void>,
    options?: ListenOptions
  ): Subscription;
  /** Resolve with the payload of the next message called `name`. */
  once(name: string, options?: ListenOptions): Promise<BindingValue>;
  /**
   * Open the app's windows and run until the app exits. The app runs on the
   * host's event loop, so timers, promises, and I/O keep working. One app
   * runs at a time.
   */
  run(options?: RunOptions | ((ui: UiHandle) => void | Promise<void>)): Promise<void>;
  render(index?: number): RenderSnapshot;
  /** Start the app without a platform, for tests and headless rendering. */
  start(): RunningApp;
  rgbaImage(width: number, height: number, pixels: Uint8Array): ImageHandle;
  pngImage(png: Uint8Array): ImageHandle;
  pngFile(path: string): ImageHandle;
  svgImage(svg: Uint8Array): ImageHandle;
  svgFile(path: string): ImageHandle;
  svgImageAtSize(width: number, height: number, svg: Uint8Array): ImageHandle;
  svgFileAtSize(width: number, height: number, path: string): ImageHandle;
  /** Register a TrueType, OpenType, WOFF, or WOFF2 font. */
  fontBytes(data: Uint8Array): FontHandle;
  /** Node only: register a font file. */
  fontFile(path: string): FontHandle;
  /** Fetch and register a font, such as a web font the page also uses. */
  fontUrl(url: string | URL, init?: RequestInit): Promise<FontHandle>;
  readonly windowCount: number;
  readonly fontResourceCount: number;
  readonly imageResourceCount: number;
}

export class WindowHandle {
  constructor(id: string);
  readonly id: string;
}

export interface FileDialogFilter {
  name: string;
  extensions: string[];
}

export interface FileDialogOptions {
  mode?: "open" | "open-multiple" | "save" | "folder" | "folders";
  title?: string;
  filters?: FileDialogFilter[];
  directory?: string;
  name?: string;
}

export function setMotionPreference(preference: "full" | "reduced" | "off" | null): void;
export function clipboardText(): string | null;
export function setClipboardText(text: string): void;
/**
 * Open `url` in the default browser or the app registered for its scheme,
 * returning whether a handler accepted it. Only `http`, `https`, and
 * `mailto` URLs open unless `setUrlPolicy` installed another policy.
 */
export function openUrl(url: string): boolean;
/**
 * Decide which URLs `openUrl` opens: `policy(url)` returns whether `url` may
 * open. `null` restores the default, which opens only `http`, `https`, and
 * `mailto` URLs.
 */
export function setUrlPolicy(policy: ((url: string) => boolean) | null): void;
/**
 * Whether the default policy lets `url` open. Call it from a policy to extend
 * the default instead of replacing it.
 */
export function urlAllowedByDefault(url: string): boolean;

/**
 * Handle errors thrown by callbacks, including rejections of async
 * callbacks. The app keeps running. `null` restores the default, which
 * logs with `console.error`.
 */
export function setErrorHandler(handler: ((error: unknown) => void) | null): void;

/** The version of the SUI native module. */
export const version: string;

export class UiHandle {
  /**
   * Show a native file dialog. Resolves with the chosen paths, or `null`
   * when cancelled; rejects when no dialog can be shown, as in browsers.
   */
  showFileDialog(options?: FileDialogOptions): Promise<string[] | null>;
  /** Ask the running app to exit. Returns `false` when it is not running. */
  requestExit(): boolean;
  /** Send a message to the app's `on` listeners. */
  emit(name: string, payload: BindingValue): boolean;
}

export interface FrameTiming {
  phase: string;
  durationMs: number;
}

export interface WidgetTiming {
  widgetId: string;
  widgetName: string;
  phase: string;
  durationMs: number;
  calls: number;
}

export interface EventRouteTrace {
  sequence: string;
  eventKind: string;
  targetId: string;
  path: string[];
  handled: boolean;
}

export interface ReactiveInvalidationTrace {
  widgetId: string;
  sourceName: string;
  version: string;
  kind: string;
  delivered: boolean;
}

export interface CommandDispatchTrace {
  sequence: string;
  name: string;
  payloadType: string;
  target: string;
  delivery: string;
  handlers: string[];
  handled: boolean;
  delivered: boolean;
}

export interface InvalidationTrace {
  target: string;
  kind: string;
  source: string;
  reason?: string;
}

export interface WidgetRebuildTrace {
  widgetId: string;
  widgetName: string;
  reason: string;
}

export class InspectorSnapshot {
  readonly windowId: string;
  readonly title: string;
  readonly tracingEnabled: boolean;
  readonly focusedWidgetId?: string;
  readonly windowFocused: boolean;
  readonly scheduledPhases: string[];
  readonly semanticsCount: number;
  readonly semanticsNodes: SemanticNode[];
  readonly widgetCount: number;
  readonly stackHostCount: number;
  readonly overlayCount: number;
  readonly timerCount: number;
  readonly asyncTaskCount: number;
  readonly requestedAnimationFrameCount: number;
  readonly widgetDiagnosticsCount: number;
  readonly eventRouteCount: number;
  readonly reactiveInvalidationCount: number;
  readonly commandDispatchCount: number;
  readonly invalidationCount: number;
  readonly widgetRebuildCount: number;
  readonly frameTimings: FrameTiming[];
  readonly widgetTimings: WidgetTiming[];
  readonly eventRoutes: EventRouteTrace[];
  readonly reactiveInvalidations: ReactiveInvalidationTrace[];
  readonly commandDispatches: CommandDispatchTrace[];
  readonly invalidations: InvalidationTrace[];
  readonly widgetRebuilds: WidgetRebuildTrace[];
}

export class RunningApp {
  uiHandle(): UiHandle;
  drain(): number;
  tick(frameTime: number): void;
  drainReadyEvents(): number;
  readonly frameTime: number;
  advanceTime(seconds: number): void;
  settleAnimations(limit?: number): number;
  screenshotPng(index?: number): Buffer;
  requestRedrawAll(): void;
  wakeWindow(window: WindowHandle): void;
  handleEventFor(window: WindowHandle, event: Event): void;
  setRenderOptions(window: WindowHandle, options: RenderOptions): void;
  setInspectorTracing(enabled?: boolean, index?: number): void;
  inspect(index?: number): InspectorSnapshot;
  render(index?: number): RenderSnapshot;
  renderWindow(window: WindowHandle): RenderSnapshot;
  needsRender(index?: number): boolean;
  /**
   * The pointer cursor the window asks for, as a CSS `cursor` keyword such
   * as `"pointer"`. It follows the widget under the pointer.
   */
  cursor(index?: number): string;
  requestRedraw(index?: number): void;
  handleEvent(event: Event, index?: number): void;
  hover(node: SemanticNode, index?: number): void;
  click(node: SemanticNode, index?: number): void;
  press(node: SemanticNode, key: string, index?: number): void;
  fill(node: SemanticNode, text: string, index?: number): void;
  /** Wait for async callbacks to settle and apply their updates. */
  idle(): Promise<void>;
  /** Node only: write a PNG screenshot of a window. */
  saveScreenshot(path: string, index?: number): Promise<void>;
  readonly windowCount: number;
  windowHandle(index: number): WindowHandle;
  windowIds(): string[];
  readonly pendingCount: number;
}

export class RendererInteropCapabilities {
  constructor(
    backend: NativeBackend,
    cpuUpload?: boolean,
    sharedTexture?: boolean,
    sharedRenderTarget?: boolean
  );
  static cpuOnly(backend: NativeBackend): RendererInteropCapabilities;
  supports(tier: InteropTier): boolean;
  readonly backend: NativeBackend;
  readonly cpuUpload: boolean;
  readonly sharedTexture: boolean;
  readonly sharedRenderTarget: boolean;
}

export class ExternalBackendHandle {
  constructor(id: string);
  readonly id: string;
  readonly isEmpty: boolean;
}

export class ExternalSync {
  static none(): ExternalSync;
  static generation(generation: string): ExternalSync;
  static timelineValue(handle: ExternalBackendHandle, value: string): ExternalSync;
  static fence(handle: ExternalBackendHandle): ExternalSync;
  readonly kind: string;
  readonly value?: string;
}

export class ExternalTextureDescriptor {
  static cpuRgba8(size: Size, pixels: Uint8Array, generation?: string): ExternalTextureDescriptor;
  static sharedTexture(
    backend: NativeBackend,
    size: Size,
    format: string,
    handle: ExternalBackendHandle,
    sync: ExternalSync,
    colorSpace?: string
  ): ExternalTextureDescriptor;
  static sharedRenderTarget(
    backend: NativeBackend,
    size: Size,
    format: string,
    handle: ExternalBackendHandle,
    sync: ExternalSync,
    colorSpace?: string
  ): ExternalTextureDescriptor;
  validate(): void;
  readonly tier: InteropTier;
  readonly size: Size;
}

export interface SemanticsQuery {
  role?: string;
  name?: string;
  text?: string;
  description?: string;
  focused?: boolean;
  visible?: boolean;
  within?: string;
}

export class SemanticNode {
  readonly id: string;
  readonly parentId?: string;
  readonly role: string;
  readonly name?: string;
  readonly value?: string;
  readonly description?: string;
  readonly bounds: Rect;
  readonly center: Point;
  readonly actions: string[];
  readonly checked?: string;
  readonly busy: boolean;
  readonly disabled: boolean;
  readonly focused: boolean;
  readonly hidden: boolean;
  readonly hovered: boolean;
  readonly selected: boolean;
  readonly expanded?: boolean;
  readonly editable: boolean;
  readonly multiline: boolean;
  readonly visible: boolean;
}

export class RenderSnapshot {
  commandCount: number;
  semanticsCount: number;
  readonly semanticsNodes: SemanticNode[];
  semanticsRoles: string[];
  semanticsNames: string[];
  semanticsValues: string[];
  semanticsDescriptions: string[];
  semanticsChecked: string[];
  semanticsBusy: boolean[];
  semanticsEditableMultiline: boolean[];
  semanticsDisabled: boolean[];
  semanticsFocused: boolean[];
  semanticsHidden: boolean[];
  semanticsHovered: boolean[];
  semanticsSelected: boolean[];
  semanticsExpanded: string[];
  fillRectCount: number;
  drawImageCount: number;
  registeredFontCount: number;
  registeredImageCount: number;
  find(query?: SemanticsQuery): SemanticNode[];
  getOne(query?: SemanticsQuery): SemanticNode;
}

export function renderWidget(widget: Widget, event?: Event): RenderSnapshot;

// BEGIN GENERATED SUI WIDGET BINDINGS
// Generated by `cargo xtask bindings generate` from bindings/widgets.sui.
// Do not edit this section by hand.

export class TextSpan {
  constructor(text: string, color?: Color, fontSize?: number, lineHeight?: number, font?: FontHandle, weight?: number, style?: FontStyle, stretch?: FontStretch);
  readonly text: string;
}

export class StatusBarSegment {
  constructor(text: ReadableState | BindingValue, tone?: SemanticTone | string, minWidth?: number, expand?: boolean);
}

export class SegmentedControlItem {
  constructor(label: string, semanticName?: string, description?: string, enabled?: boolean);
}

export class TableColumn {
  constructor(title: string, width?: number, minWidth?: number, alignment?: "start" | "center" | "end" | "left" | "right", numeric?: boolean);
}

export class TableRow {
  constructor(cells: string[]);
}

export interface LabelOptions {
  semanticName?: string;
  color?: Color;
  fontSize?: number;
  lineHeight?: number;
  weight?: number;
  singleLine?: boolean;
  selectable?: boolean;
}

export function label(value: ReadableState | BindingValue, options?: LabelOptions): Widget;

export interface ButtonOptions {
  onPress?: () => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  appearance?: "filled" | "tonal" | "outline" | "ghost";
  tone?: SemanticTone | string;
  icon?: IconGlyph | string;
  minWidth?: number;
  semanticName?: string;
  description?: string;
}

export function button(label: ReadableState | BindingValue, options?: ButtonOptions): Widget;

export interface IconOptions {
  semanticName?: string;
  size?: number;
  color?: Color;
}

export function icon(glyph: IconGlyph | string, options?: IconOptions): Widget;

export interface IconButtonOptions {
  selected?: ReadableState | boolean | number;
  enabled?: ReadableState | boolean | number;
  size?: number;
  iconSize?: number;
  description?: string;
  onPress?: () => void | Promise<void>;
}

export function iconButton(glyph: IconGlyph | string, label: ReadableState | BindingValue, options?: IconButtonOptions): Widget;

export interface LinkOptions {
  semanticName?: string;
  enabled?: ReadableState | boolean | number;
  onOpen?: (url: string) => void | Promise<void>;
}

export function link(label: ReadableState | BindingValue, url: ReadableState | BindingValue, options?: LinkOptions): Widget;

export interface CheckboxOptions {
  checked?: WritableState<boolean> | boolean | number;
  onChange?: (checked: boolean) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  semanticName?: string;
}

export function checkbox(label: ReadableState | BindingValue, options?: CheckboxOptions): Widget;

export interface SwitchOptions {
  checked?: WritableState<boolean> | boolean | number;
  onChange?: (checked: boolean) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  semanticName?: string;
}

export function switchControl(label: ReadableState | BindingValue, options?: SwitchOptions): Widget;

export interface RadioButtonOptions {
  checked?: WritableState<boolean> | boolean | number;
  onChange?: (checked: boolean) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  semanticName?: string;
}

export function radioButton(label: ReadableState | BindingValue, options?: RadioButtonOptions): Widget;

export interface RadioGroupOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function radioGroup(name: ReadableState | BindingValue, options: string[], config?: RadioGroupOptions): Widget;

export interface SegmentedControlOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function segmentedControl(name: ReadableState | BindingValue, items: SegmentedControlItem[], options?: SegmentedControlOptions): Widget;

export interface BreadcrumbOptions {
  current?: WritableState<number> | number | boolean;
  onActivate?: (index: number, value: string) => void | Promise<void>;
}

export function breadcrumb(name: ReadableState | BindingValue, items: string[], options?: BreadcrumbOptions): Widget;

export interface PathBarOptions {
  current?: WritableState<number> | number | boolean;
  onActivate?: (index: number, value: string) => void | Promise<void>;
}

export function pathBar(name: ReadableState | BindingValue, items: string[], options?: PathBarOptions): Widget;

export interface ListViewOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  appearance?: "framed" | "plain";
}

export function listView(name: ReadableState | BindingValue, items: (string | ListItem)[], options?: ListViewOptions): Widget;

export interface TableOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function table(name: ReadableState | BindingValue, columns: TableColumn[], rows: TableRow[], options?: TableOptions): Widget;

export interface DataGridOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function dataGrid(name: ReadableState | BindingValue, columns: TableColumn[], rows: TableRow[], options?: DataGridOptions): Widget;

export interface SliderOptions {
  value?: WritableState<number> | number | boolean;
  min?: number;
  max?: number;
  step?: number;
  onChange?: (value: number) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function slider(name: ReadableState | BindingValue, options?: SliderOptions): Widget;

export interface NumberInputOptions {
  value?: WritableState<number> | number | boolean;
  min?: number;
  max?: number;
  step?: number;
  precision?: number;
  onChange?: (value: number) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function numberInput(name: ReadableState | BindingValue, options?: NumberInputOptions): Widget;

export interface SelectOptions {
  selected?: WritableState<number> | number | boolean;
  placeholder?: string;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function select(name: ReadableState | BindingValue, options: string[], config?: SelectOptions): Widget;

export interface ProgressBarOptions {
  value?: ReadableState | number | boolean;
  min?: number;
  max?: number;
  showValue?: boolean;
}

export function progressBar(name: ReadableState | BindingValue, options?: ProgressBarOptions): Widget;

export interface SignalMeterOptions {
  active?: ReadableState | boolean | number;
  description?: string;
  bars?: number;
  size?: Size;
}

export function signalMeter(name: ReadableState | BindingValue, options?: SignalMeterOptions): Widget;

export interface StatusBadgeOptions {
  tone?: SemanticTone | string;
  icon?: IconGlyph | string;
  minWidth?: number;
}

export function statusBadge(label: ReadableState | BindingValue, options?: StatusBadgeOptions): Widget;

export interface StatusBarOptions {
  name?: string;
  description?: ReadableState | BindingValue;
  height?: number;
}

export function statusBar(segments: StatusBarSegment[], options?: StatusBarOptions): Widget;

export interface DetailRowOptions {
  maxValueLines?: number;
}

export function detailRow(label: ReadableState | BindingValue, value: ReadableState | BindingValue, options?: DetailRowOptions): Widget;

export interface BusyIndicatorOptions {
  label?: ReadableState | BindingValue;
  size?: number;
}

export function busyIndicator(name: ReadableState | BindingValue, options?: BusyIndicatorOptions): Widget;

export interface TextInputOptions {
  value?: WritableState<string> | BindingValue;
  placeholder?: string;
  onChange?: (value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  readOnly?: boolean;
  onSubmit?: (value: string) => void | Promise<void>;
  onFocusChange?: (focused: boolean) => void | Promise<void>;
}

export function textInput(name: ReadableState | BindingValue, options?: TextInputOptions): Widget;

export interface TextAreaOptions {
  value?: WritableState<string> | BindingValue;
  placeholder?: string;
  onChange?: (value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  readOnly?: boolean;
  onSubmit?: (value: string) => void | Promise<void>;
  onFocusChange?: (focused: boolean) => void | Promise<void>;
}

export function textArea(name: ReadableState | BindingValue, options?: TextAreaOptions): Widget;

export interface RichTextOptions {
  semanticName?: string;
  minWidth?: number;
  minHeight?: number;
}

export function richText(spans: TextSpan[], options?: RichTextOptions): Widget;

export class RichDocument {
  constructor(markdown?: string);
  readonly revision: string;
  readonly markdown: string;
  setMarkdown(markdown: string): boolean;
  appendMarkdown(fragment: string): boolean;
  lastUpdate(): RichDocumentUpdate;
  appendAttachment(name: string, options?: RichAttachmentOptions): string;
  appendExtension(renderer: string, title: string, options?: RichExtensionOptions): string;
}

export class RichDocumentUpdate {
  readonly revision: string;
  readonly reparsedStart: number;
  readonly reparsedEnd: number;
  readonly reusedPrefixBlocks: number;
  readonly changedBlockIds: string[];
  readonly appendOnly: boolean;
}

export interface RichDocumentViewOptions {
  onLink?: (destination: string) => void | Promise<void>;
  onImage?: (source: string) => void | Promise<void>;
  onAttachment?: (blockId: string) => void | Promise<void>;
  style?: RichDocumentStyle | "article" | "compact";
}

export function richDocumentView(document: RichDocument, options?: RichDocumentViewOptions): Widget;

export interface ImageOptions {
  semanticName?: string;
  fit?: ImageFit;
  size?: Size;
}

export function image(image: ImageHandle, options?: ImageOptions): Widget;

export interface ColorSwatchOptions {
  size?: Size;
  readOnly?: boolean;
  onPress?: () => void | Promise<void>;
}

export function colorSwatch(name: string, color: Color, options?: ColorSwatchOptions): Widget;

export interface SeparatorOptions {
  axis?: Axis;
  name?: string;
  inset?: number;
  thickness?: number;
  length?: number;
}

export function separator(options?: SeparatorOptions): Widget;

export interface EmptyStateOptions {
  name?: string;
  detail?: string;
  icon?: IconGlyph | string;
  action?: Widget;
  background?: Color;
  transparent?: boolean;
}

export function emptyState(title: string, description: string, options?: EmptyStateOptions): Widget;

export interface SurfaceOptions {
  role?: SurfaceRole | string;
  name?: string;
  border?: SurfaceBorder | string;
  elevation?: SurfaceElevation | string;
  cornerRadius?: number;
  padding?: number;
  fillWidth?: boolean;
  fillHeight?: boolean;
}

export function surface(child: Widget, options?: SurfaceOptions): Widget;

export interface ToolbarOptions {
  axis?: Axis;
  name?: string;
  extent?: number;
  padding?: number;
  gap?: number;
  background?: Color;
  divider?: boolean;
}

export function toolbar(children: Widget[], options?: ToolbarOptions): Widget;

export interface ColumnOptions {
  gap?: number;
  justify?: "start" | "center" | "end" | "space-between" | "space-around" | "space-evenly";
  alignItems?: "start" | "center" | "end" | "stretch" | "baseline";
  wrap?: boolean;
}

export function column(children: Widget[], options?: ColumnOptions): Widget;

export interface RowOptions {
  gap?: number;
  justify?: "start" | "center" | "end" | "space-between" | "space-around" | "space-evenly";
  alignItems?: "start" | "center" | "end" | "stretch" | "baseline";
  wrap?: boolean;
}

export function row(children: Widget[], options?: RowOptions): Widget;

export interface FlexItemOptions {
  grow?: number;
  shrink?: number;
  basis?: number;
  minWidth?: number;
  minHeight?: number;
  maxWidth?: number;
  maxHeight?: number;
  alignSelf?: "start" | "center" | "end" | "stretch" | "baseline";
}

export function flexItem(child: Widget, options?: FlexItemOptions): Widget;

export function rebuildOnChange(states: ReadableState[], build: () => Widget): Widget;

export interface GridCellOptions {
  rowSpan?: number;
  columnSpan?: number;
  horizontal?: "start" | "center" | "end" | "stretch";
  vertical?: "start" | "center" | "end" | "stretch";
}

export function gridCell(child: Widget, row: number, column: number, options?: GridCellOptions): Widget;

export interface FocusScopeOptions {
  controller?: FocusController;
}

export function focusScope(child: Widget, options?: FocusScopeOptions): Widget;

export function spacer(): Widget;

export interface GridOptions {
  columns?: number | (number | string)[];
  name?: string;
  gap?: number;
  columnGap?: number;
  rowGap?: number;
  rows?: (number | string)[];
}

export function grid(children: Widget[], options?: GridOptions): Widget;

export interface AspectRatioOptions {
  fit?: "contain" | "cover";
  horizontal?: "start" | "center" | "end" | "stretch";
  vertical?: "start" | "center" | "end" | "stretch";
}

export function aspectRatio(child: Widget, ratio: number, options?: AspectRatioOptions): Widget;

export interface SafeAreaOptions {
  edges?: string;
  minimumLeft?: number;
  minimumTop?: number;
  minimumRight?: number;
  minimumBottom?: number;
}

export function safeArea(child: Widget, options?: SafeAreaOptions): Widget;

export interface PresenceOptions {
  shown?: ReadableState | boolean | number;
  collapse?: boolean;
  appear?: boolean;
}

export function presence(child: Widget, options?: PresenceOptions): Widget;

export interface LayoutTransitionOptions {
  duration?: number;
  easing?: "linear" | "ease-in" | "ease-out" | "ease-in-out";
}

export function layoutTransition(child: Widget, options?: LayoutTransitionOptions): Widget;

export interface AdaptiveViewOptions {
  mediumBreakpoint?: number;
  expandedBreakpoint?: number;
  onClassChange?: (value: "compact" | "medium" | "expanded") => void | Promise<void>;
}

export function adaptiveView(compact: Widget, medium: Widget, expanded: Widget, options?: AdaptiveViewOptions): Widget;

export class ConstraintCase {
  constructor(child: Widget, minWidth?: number, maxWidth?: number, minHeight?: number, maxHeight?: number, minAspectRatio?: number, maxAspectRatio?: number, orientation?: "any" | "portrait" | "landscape");
}

export function constraintView(cases: ConstraintCase[], fallback: Widget): Widget;

export class FocusController {
  constructor();
  focus(): void;
}

export class ScrollController {
  constructor();
  readonly offset: Point;
  readonly maxOffset: Point;
  readonly viewportSize: Size;
  readonly contentSize: Size;
  scrollTo(x?: number, y?: number): void;
  scrollToItem(index: number): void;
}

export class ResponsiveSidebarState {
  constructor(expanded?: boolean, overlayOpen?: boolean);
  readonly expanded: boolean;
  readonly overlayOpen: boolean;
  setExpanded(expanded: boolean): boolean;
  toggleExpanded(): boolean;
  openOverlay(): boolean;
  closeOverlay(): boolean;
  toggleOverlay(): boolean;
}

export interface ResponsiveSidebarOptions {
  name?: string;
  mediumBreakpoint?: number;
  expandedBreakpoint?: number;
  railWidth?: number;
  overlayWidth?: number;
  dismissOnScrim?: boolean;
  onModeChange?: (mode: "overlay-closed" | "overlay-open" | "rail" | "inline") => void | Promise<void>;
}

export function responsiveSidebar(state: ResponsiveSidebarState, sidebar: Widget, content: Widget, options?: ResponsiveSidebarOptions): Widget;

export class MasterDetailState {
  constructor(route?: "master" | "detail");
  readonly route: "master" | "detail";
  setRoute(route: "master" | "detail"): boolean;
  showMaster(): boolean;
  showDetail(): boolean;
}

export interface MasterDetailOptions {
  mediumBreakpoint?: number;
  expandedBreakpoint?: number;
  masterWidth?: number;
}

export function masterDetail(state: MasterDetailState, master: Widget, detail: Widget, options?: MasterDetailOptions): Widget;

export function overlayHost(child: Widget): Widget;

export class NotificationCenter {
  constructor();
  notify(title: string, message: string, options?: NotificationOptions): string;
  dismiss(id: string): boolean;
  clear(): boolean;
  readonly size: number;
}

export interface NotificationHostOptions {
  width?: number;
}

export function notificationHost(center: NotificationCenter, options?: NotificationHostOptions): Widget;

export class VirtualListItem {
  constructor(key: string, text: string);
  readonly key: string;
  readonly text: string;
}

export class VirtualListModel {
  constructor(name: string, items?: VirtualListItem[]);
  readonly size: number;
  append(item: VirtualListItem): boolean;
  prepend(items: VirtualListItem[]): boolean;
  update(item: VirtualListItem): boolean;
  remove(key: string): boolean;
  moveTo(key: string, index: number): boolean;
  replace(items: VirtualListItem[]): boolean;
}

export class VirtualTableColumn {
  constructor(key: string, title: string, width?: number, minWidth?: number, maxWidth?: number, resizable?: boolean, alignment?: "start" | "center" | "end" | "left" | "right", sortDirection?: "ascending" | "descending");
  readonly key: string;
  readonly title: string;
}

export class VirtualTableRow {
  constructor(key: string, cells: string[]);
  readonly key: string;
  readonly cells: string[];
}

export class TableModel {
  constructor(rows?: VirtualTableRow[]);
  readonly size: number;
  get(key: string): string[] | null;
  replace(rows: VirtualTableRow[]): boolean;
  append(row: VirtualTableRow): boolean;
  insert(index: number, row: VirtualTableRow): boolean;
  update(row: VirtualTableRow): boolean;
  remove(key: string): boolean;
  setSort(columnKey?: string, direction?: "ascending" | "descending"): boolean;
}

export class CanvasViewport {
  constructor(panX?: number, panY?: number, zoom?: number, rotation?: number);
  readonly panX: number;
  readonly panY: number;
  readonly zoom: number;
  readonly rotation: number;
}

export class CanvasStroke {
  constructor(color: Color, width?: number);
  readonly color: Color;
  readonly width: number;
}

export class CanvasShape {
  static path(path: Path, fill?: Color, stroke?: CanvasStroke): CanvasShape;
  static rect(rect: Rect, fill?: Color, stroke?: CanvasStroke): CanvasShape;
  static circle(center: Point, radius: number, fill?: Color, stroke?: CanvasStroke): CanvasShape;
  static polyline(points: Point[], stroke: CanvasStroke): CanvasShape;
}

export interface CanvasOptions {
  shapes?: CanvasShape[];
  viewport?: CanvasViewport;
  drawStroke?: CanvasStroke;
  desiredSize?: Size;
}

export function canvas(name: string, options?: CanvasOptions): Widget;

export interface CanvasRulerOptions {
  viewport?: CanvasViewport;
  viewportSize?: Size;
  extent?: number;
}

export function canvasRuler(axis: Axis, name: string, documentSize: Size, options?: CanvasRulerOptions): Widget;

export class PixelCanvasExport {
  readonly revision: string;
  readonly name: string;
  readonly width: number;
  readonly height: number;
  readonly rgba8: Uint8Array;
}

export class PixelCanvasState {
  constructor();
  tool: "brush" | "eraser" | "fill" | "pan";
  brushColor: Color;
  brushSize: number;
  brushOpacity: number;
  brushShape: "square" | "round";
  blendMode: "normal" | "multiply" | "screen" | "overlay";
  editable: boolean;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly canClear: boolean;
  undo(): void;
  redo(): void;
  clear(): void;
  fitView(): void;
  actualSize(): void;
  zoomIn(): void;
  zoomOut(): void;
  requestExport(): void;
  latestExport(): PixelCanvasExport | undefined;
}

export interface PixelCanvasOptions {
  paperColor?: Color;
  desiredSize?: Size;
  viewport?: CanvasViewport;
  fitOnFirstLayout?: boolean;
  pixels?: Color[];
}

export function pixelCanvas(state: PixelCanvasState, name: string, width: number, height: number, options?: PixelCanvasOptions): Widget;

export class DragScope {
  constructor();
  readonly active: boolean;
}

export interface DragDropHostOptions {
  onExternalHover?: (paths: string[]) => void | Promise<void>;
  onExternalDrop?: (path: string) => void | Promise<void>;
  onExternalCancel?: () => void | Promise<void>;
  externalFilePreview?: boolean;
}

export function dragDropHost(scope: DragScope, child: Widget, options?: DragDropHostOptions): Widget;

export interface DraggableOptions {
  effect?: "copy" | "move" | "link";
  previewLabel?: string;
  threshold?: number;
  onStart?: (payload: string) => void | Promise<void>;
  onEnd?: (payload: string) => void | Promise<void>;
  dockPanel?: string;
}

export function draggable(scope: DragScope, child: Widget, payload: string, options?: DraggableOptions): Widget;

export interface DropTargetOptions {
  effect?: "none" | "copy" | "move" | "link";
  onDrop?: (payload: string) => void | Promise<void>;
  onHoverChange?: (hovered: boolean) => void | Promise<void>;
  onDockPanelDrop?: (panel: string) => void | Promise<void>;
  dwellSeconds?: number;
  onDwell?: () => void | Promise<void>;
  onFileOver?: (paths: string[], x: number, y: number) => void | Promise<void>;
  onFileDrop?: (paths: string[], x: number, y: number) => void | Promise<void>;
  highlight?: boolean;
}

export function dropTarget(scope: DragScope, child: Widget, options?: DropTargetOptions): Widget;

export interface VirtualListOptions {
  estimatedRowHeight?: number;
  gap?: number;
  padding?: number;
  rowPadding?: number;
  overscanViewports?: number;
  cacheCapacity?: number;
  selectable?: boolean;
  transparent?: boolean;
  stickToEnd?: boolean;
  overlayScrollBars?: boolean;
  onChange?: (key: string) => void | Promise<void>;
  onNearStart?: () => void | Promise<void>;
  onNearEnd?: () => void | Promise<void>;
}

export function virtualList(name: string, model: VirtualListModel, options?: VirtualListOptions): Widget;

export interface VirtualTableOptions {
  selected?: TableSelectionState;
  rowHeight?: number;
  onChange?: (key: string) => void | Promise<void>;
  onRowActivate?: (key: string) => void | Promise<void>;
  onHeaderActivate?: (columnKey: string) => void | Promise<void>;
  onColumnResize?: (columnKey: string, width: number) => void | Promise<void>;
  onNearEnd?: () => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function virtualTable(name: string, columns: VirtualTableColumn[], model: TableModel, options?: VirtualTableOptions): Widget;

export interface ScrollViewOptions {
  axes?: ScrollAxes;
  name?: string;
  controller?: ScrollController;
}

export function scrollView(child: Widget, options?: ScrollViewOptions): Widget;

export interface ExternalSurfaceOptions {
  desiredSize?: Size;
  name?: string;
}

export function externalSurface(texture: ExternalTextureDescriptor, options?: ExternalSurfaceOptions): Widget;

export class ListItem {
  constructor(label: string, detail?: string, trailing?: string, icon?: IconGlyph | string, semanticName?: string, description?: string, enabled?: boolean);
  readonly label: string;
}

export class TreeItem {
  constructor(label: string, detail?: string, expanded?: boolean, enabled?: boolean, children?: TreeItem[]);
}

export interface TreeViewOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function treeView(name: ReadableState | BindingValue, items: TreeItem[], options?: TreeViewOptions): Widget;

export class LayerListItem {
  constructor(label: string, detail?: string, visible?: boolean, locked?: boolean, enabled?: boolean);
}

export interface LayerListOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function layerList(name: ReadableState | BindingValue, items: LayerListItem[], options?: LayerListOptions): Widget;

export class MenuItem {
  constructor(label: string, shortcut?: string, enabled?: boolean, destructive?: boolean, separatorBefore?: boolean, submenu?: MenuItem[]);
}

export class ToolPaletteItem {
  constructor(icon: IconGlyph | string, label: string, enabled?: boolean);
}

export class ColorPaletteSwatch {
  constructor(name: string, color: Color);
  readonly name: string;
  readonly color: Color;
}

export interface MenuOptions {
  highlighted?: WritableState<number> | number | boolean;
  onActivate?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function menu(name: ReadableState | BindingValue, items: MenuItem[], options?: MenuOptions): Widget;

export interface ContextMenuOptions {
  onActivate?: (index: number, value: string) => void | Promise<void>;
}

export function contextMenu(name: string, trigger: Widget, items: MenuItem[], options?: ContextMenuOptions): Widget;

export interface TabBarOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function tabBar(name: ReadableState | BindingValue, tabs: string[], options?: TabBarOptions): Widget;

export interface TabsOptions {
  selected?: WritableState<number> | number | boolean;
  panels?: Widget[];
  onChange?: (index: number, label: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function tabs(name: ReadableState | BindingValue, tabs: string[], options?: TabsOptions): Widget;

export interface DialogOptions {
  open?: WritableState<boolean> | boolean | number;
  description?: string;
  modal?: boolean;
  dismissOnScrim?: boolean;
  maxWidth?: number;
  actions?: Widget[];
  onDismiss?: () => void | Promise<void>;
}

export function dialog(title: ReadableState | BindingValue, content: Widget, options?: DialogOptions): Widget;

export interface CommandPaletteOptions {
  description?: string;
  open?: WritableState<boolean> | boolean | number;
  maxWidth?: number;
  onDismiss?: () => void | Promise<void>;
}

export function commandPalette(name: string, content: Widget, options?: CommandPaletteOptions): Widget;

export interface PaddingOptions {
  padding?: number;
  top?: number;
  right?: number;
  bottom?: number;
  fillChildWidth?: boolean;
  fillChildHeight?: boolean;
}

export function padding(child: Widget, options?: PaddingOptions): Widget;

export interface AlignOptions {
  horizontal?: "start" | "center" | "end" | "stretch";
  vertical?: "start" | "center" | "end" | "stretch";
}

export function align(child: Widget, options?: AlignOptions): Widget;

export function background(child: Widget, color: Color): Widget;

export function themeScope(child: Widget, theme: Theme): Widget;

export function shaderEffect(child: Widget, shader: Shader): Widget;

export function cursorRegion(child: Widget, cursor: "default" | "context-menu" | "help" | "pointer" | "progress" | "wait" | "cell" | "crosshair" | "text" | "vertical-text" | "alias" | "copy" | "move" | "no-drop" | "not-allowed" | "grab" | "grabbing" | "e-resize" | "n-resize" | "ne-resize" | "nw-resize" | "s-resize" | "se-resize" | "sw-resize" | "w-resize" | "ew-resize" | "ns-resize" | "nesw-resize" | "nwse-resize" | "col-resize" | "row-resize" | "all-scroll" | "zoom-in" | "zoom-out"): Widget;

export interface SizedBoxOptions {
  child?: Widget;
  width?: number;
  height?: number;
}

export function sizedBox(options?: SizedBoxOptions): Widget;

export interface StackOptions {
  axis?: Axis;
  gap?: number;
  alignment?: "start" | "center" | "end" | "stretch";
}

export function stack(children: Widget[], options?: StackOptions): Widget;

export interface SemanticRegionOptions {
  description?: ReadableState | BindingValue;
  role?: string;
}

export function semanticRegion(name: ReadableState | BindingValue, child: Widget, options?: SemanticRegionOptions): Widget;

export interface FormRowOptions {
  stacked?: boolean;
  labelWidth?: number;
  controlWidth?: number;
  gap?: number;
}

export function formRow(label: string, control: Widget, options?: FormRowOptions): Widget;

export interface FieldGroupOptions {
  gap?: number;
  padding?: number;
  maxWidth?: number;
  fillWidth?: boolean;
}

export function fieldGroup(children: Widget[], options?: FieldGroupOptions): Widget;

export interface FormSectionOptions {
  description?: string;
  headerAction?: Widget;
  padding?: number;
  bodyGap?: number;
  headerGap?: number;
  maxWidth?: number;
  fillWidth?: boolean;
  cornerRadius?: number;
  elevation?: SurfaceElevation | string;
}

export function formSection(title: string, child: Widget, options?: FormSectionOptions): Widget;

export interface PanelSectionOptions {
  headerAction?: Widget;
  gap?: number;
  actionGap?: number;
  collapsible?: boolean;
  expanded?: boolean;
}

export function panelSection(title: string, child: Widget, options?: PanelSectionOptions): Widget;

export interface DockPanelOptions {
  name?: string;
  headerHeight?: number;
  padding?: number;
  background?: Color;
  headerBackground?: Color;
}

export function dockPanel(title: string, child: Widget, options?: DockPanelOptions): Widget;

export function statusBarHost(content: Widget, statusBar: Widget): Widget;

export interface TooltipOptions {
  placement?: "above" | "below";
}

export function tooltip(text: string, child: Widget, options?: TooltipOptions): Widget;

export interface PopoverOptions {
  open?: WritableState<boolean> | boolean | number;
  onOpenChange?: (open: boolean) => void | Promise<void>;
}

export function popover(name: string, trigger: Widget, content: Widget, options?: PopoverOptions): Widget;

export interface ToolPaletteOptions {
  selected?: WritableState<number> | number | boolean;
  axis?: Axis;
  onChange?: (index: number, value: string) => void | Promise<void>;
  extent?: number;
  padding?: number;
  gap?: number;
  itemSize?: number;
  iconSize?: number;
  background?: Color;
  divider?: boolean;
  enabled?: ReadableState | boolean | number;
}

export function toolPalette(name: string, items: ToolPaletteItem[], options?: ToolPaletteOptions): Widget;

export interface PresetStripOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  itemWidth?: number;
  itemHeight?: number;
  gap?: number;
  enabled?: ReadableState | boolean | number;
}

export function presetStrip(name: string, presets: string[], options?: PresetStripOptions): Widget;

export interface BrowserTabBarOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, value: string) => void | Promise<void>;
  onClose?: (index: number, value: string) => void | Promise<void>;
}

export function browserTabBar(name: string, tabs: string[], options?: BrowserTabBarOptions): Widget;

export interface ColorPaletteOptions {
  selected?: WritableState<number> | number | boolean;
  onChange?: (index: number, name: string, color: Color) => void | Promise<void>;
  columns?: number;
  swatchSize?: number;
  gap?: number;
  enabled?: ReadableState | boolean | number;
}

export function colorPalette(name: string, swatches: ColorPaletteSwatch[], options?: ColorPaletteOptions): Widget;

export interface ColorPickerOptions {
  color?: Color;
  onChange?: (color: Color) => void | Promise<void>;
  showAlpha?: boolean;
  compact?: boolean;
  enabled?: ReadableState | boolean | number;
}

export function colorPicker(name: string, options?: ColorPickerOptions): Widget;

export interface SimpleColorPickerOptions {
  color?: Color;
  mode?: "hsl" | "hsv" | "rgb" | "oklch";
  onChange?: (color: Color) => void | Promise<void>;
  showAlpha?: boolean;
  compact?: boolean;
}

export function simpleColorPicker(name: string, options?: SimpleColorPickerOptions): Widget;

export class BrushPreviewSpec {
  constructor(color: Color, size?: number, opacity?: number, shape?: "round" | "square");
  readonly color: Color;
  readonly size: number;
  readonly opacity: number;
  readonly shape: "round" | "square";
}

export interface PasswordInputOptions {
  value?: WritableState<string> | BindingValue;
  placeholder?: string;
  onChange?: (value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
  readOnly?: boolean;
  onSubmit?: (value: string) => void | Promise<void>;
  onFocusChange?: (focused: boolean) => void | Promise<void>;
}

export function passwordInput(name: ReadableState | BindingValue, options?: PasswordInputOptions): Widget;

export interface DateTimeInputOptions {
  value?: WritableState<string> | BindingValue;
  placeholder?: string;
  onChange?: (value: string) => void | Promise<void>;
  enabled?: ReadableState | boolean | number;
}

export function dateTimeInput(name: ReadableState | BindingValue, options?: DateTimeInputOptions): Widget;

export interface ActionCardOptions {
  icon?: IconGlyph | string;
  tone?: SemanticTone | string;
  enabled?: ReadableState | boolean | number;
  onPress?: () => void | Promise<void>;
}

export function actionCard(title: string, description: string, options?: ActionCardOptions): Widget;

export interface BrushPreviewOptions {
  kind?: string;
  size?: Size;
}

export function brushPreview(name: string, spec: BrushPreviewSpec, options?: BrushPreviewOptions): Widget;

export interface CommandGroupOptions {
  axis?: Axis;
  padding?: number;
  gap?: number;
  cornerRadius?: number;
  background?: Color;
  border?: Color;
}

export function commandGroup(name: string, children: Widget[], options?: CommandGroupOptions): Widget;

export interface CoverageDotsOptions {
  tone?: SemanticTone | string;
  maxDots?: number;
  showLabel?: boolean;
  minWidth?: number;
}

export function coverageDots(name: string, current: number, target: number, options?: CoverageDotsOptions): Widget;

export interface DockOptions {
  top?: Widget;
  topHeight?: number;
  bottom?: Widget;
  bottomHeight?: number;
  fallbackWidth?: number;
  fallbackBodyHeight?: number;
}

export function dock(body: Widget, options?: DockOptions): Widget;

export interface FixedPaneSplitOptions {
  axis?: Axis;
  fixedPane?: "first" | "second";
  fixedExtent?: number;
  dividerExtent?: number;
  fallbackFlexibleExtent?: number;
}

export function fixedPaneSplit(first: Widget, divider: Widget, second: Widget, options?: FixedPaneSplitOptions): Widget;

export interface FramedFieldOptions {
  name?: string;
  description?: string;
  padding?: number;
  minHeight?: number;
  fillWidth?: boolean;
  focused?: ReadableState | boolean | number;
  invalid?: ReadableState | boolean | number;
}

export function framedField(child: Widget, options?: FramedFieldOptions): Widget;

export interface MeasuredBottomDockOptions {
  fallbackSize?: Size;
}

export function measuredBottomDock(body: Widget, bottom: Widget, options?: MeasuredBottomDockOptions): Widget;

export interface PlacementBadgeOptions {
  icon?: IconGlyph | string;
  tone?: SemanticTone | string;
  current?: number;
  target?: number;
  minWidth?: number;
}

export function placementBadge(label: ReadableState | BindingValue, options?: PlacementBadgeOptions): Widget;

export interface PropertyRowOptions {
  stacked?: boolean;
  labelWidth?: number;
  controlWidth?: number;
  gap?: number;
}

export function propertyRow(label: string, control: Widget, options?: PropertyRowOptions): Widget;

export interface SectionLabelOptions {
  semanticName?: string;
  color?: Color;
}

export function sectionLabel(label: string, options?: SectionLabelOptions): Widget;

export interface SideSheetOptions {
  description?: string;
  open?: WritableState<boolean> | boolean | number;
  modal?: boolean;
  dismissOnScrim?: boolean;
  placement?: "left" | "right";
  width?: number;
  headerAction?: Widget;
  actions?: Widget[];
  onDismiss?: () => void | Promise<void>;
}

export function sideSheet(title: string, body: Widget, options?: SideSheetOptions): Widget;

export interface BottomSheetOptions {
  description?: string;
  open?: WritableState<boolean> | boolean | number;
  modal?: boolean;
  dismissOnScrim?: boolean;
  height?: number;
  headerAction?: Widget;
  actions?: Widget[];
  onDismiss?: () => void | Promise<void>;
}

export function bottomSheet(title: string, body: Widget, options?: BottomSheetOptions): Widget;

export interface SplitViewOptions {
  axis?: Axis;
  name?: string;
  ratio?: WritableState<number> | number | boolean;
  minFirst?: number;
  minSecond?: number;
  dividerThickness?: number;
  onChange?: (ratio: number) => void | Promise<void>;
}

export function splitView(first: Widget, second: Widget, options?: SplitViewOptions): Widget;

export interface SwitchViewOptions {
  selected?: ReadableState | number | boolean;
}

export function switchView(children: Widget[], options?: SwitchViewOptions): Widget;

export interface TrailingSlotRowOptions {
  trailingWidth?: number;
  trailingHeight?: number;
  gap?: number;
}

export function trailingSlotRow(body: Widget, trailing: Widget, options?: TrailingSlotRowOptions): Widget;

export class FloatingStackWindow {
  constructor(bounds: Rect, child: Widget);
}

export class FloatingView {
  constructor(title: string, bounds: Rect, child: Widget, minSize?: Size, visible?: boolean);
  readonly title: string;
  readonly bounds: Rect;
  readonly minSize: Size;
  readonly visible: boolean;
}

export class FloatingViewSnapshot {
  readonly id: string;
  readonly title: string;
  readonly bounds: Rect;
  readonly minSize: Size;
  readonly visible: boolean;
  readonly maximized: boolean;
}

export class FloatingWorkspaceState {
  constructor();
  views(): FloatingViewSnapshot[];
  setVisible(id: string, visible: boolean): boolean;
  setBounds(id: string, bounds: Rect): boolean;
  bringToFront(id: string): boolean;
  setMaximized(id: string, maximized: boolean): boolean;
}

export interface FloatingWorkspaceOptions {
  name?: string;
}

export function floatingWorkspace(state: FloatingWorkspaceState, views: FloatingView[], options?: FloatingWorkspaceOptions): Widget;

export class DockNode {
  static empty(): DockNode;
  static tabs(panelIds: string[], active?: string): DockNode;
  static split(axis: Axis, fraction: number, first: DockNode, second: DockNode): DockNode;
}

export class DockFloatingGroup {
  constructor(id: string, panelIds: string[], active: string, bounds: Rect);
  readonly id: string;
  readonly panelIds: string[];
  readonly active: string;
  readonly bounds: Rect;
}

export class DockLayout {
  constructor(root: DockNode, floating?: DockFloatingGroup[], hidden?: string[]);
  readonly root: DockNode;
  readonly floating: DockFloatingGroup[];
  readonly hidden: string[];
  retainPanels(panelIds: string[]): DockLayout;
}

export class DockPanelOptions {
  constructor(title: string, icon?: IconGlyph | string, closable?: boolean, dirty?: boolean, minSize?: Size);
  readonly title: string;
  readonly icon: string | null;
  readonly closable: boolean;
  readonly dirty: boolean;
  readonly minSize: Size;
}

export class DockPlacement {
  static root(zone?: "center" | "left" | "right" | "top" | "bottom"): DockPlacement;
  static beside(target: string, zone?: "center" | "left" | "right" | "top" | "bottom"): DockPlacement;
  static floating(bounds: Rect): DockPlacement;
  static hidden(): DockPlacement;
}

export class DockState {
  constructor(layout?: DockLayout);
  snapshot(): DockLayout;
  apply(layout: DockLayout): boolean;
  dock(panel: string, target: string, zone?: "center" | "left" | "right" | "top" | "bottom"): boolean;
  dockToRoot(panel: string, zone?: "center" | "left" | "right" | "top" | "bottom"): boolean;
  floatPanel(panel: string, bounds: Rect): string;
  hide(panel: string): boolean;
  show(panel: string): boolean;
  activate(panel: string): boolean;
  dockTab(panel: string, anchor: string, after?: boolean): boolean;
  addPanel(panel: string, options: DockPanelOptions, placement?: DockPlacement): void;
  removePanel(panel: string): boolean;
  updatePanel(panel: string, options: DockPanelOptions): void;
  isRegistered(panel: string): boolean;
}

export class DockPanelSpec {
  constructor(id: string, title: string, child: Widget, icon?: IconGlyph | string, closable?: boolean, dirty?: boolean, minSize?: Size);
  readonly id: string;
  readonly title: string;
  readonly options: DockPanelOptions;
}

export interface DockWorkspaceOptions {
  name?: string;
  panelBuilder?: (panel: string) => Widget;
  onCloseRequest?: (panel: string) => "hide" | "remove" | "keep";
  loneTabHeader?: boolean;
  dragScope?: DragScope;
}

export function dockWorkspace(state: DockState, panels: DockPanelSpec[], options?: DockWorkspaceOptions): Widget;

export interface FloatingStackOptions {
  name?: string;
}

export function floatingStack(windows: FloatingStackWindow[], options?: FloatingStackOptions): Widget;

export interface VirtualScrollViewOptions {
  name?: string;
  padding?: number;
  gap?: number;
  controller?: ScrollController;
}

export function virtualScrollView(children: Widget[], options?: VirtualScrollViewOptions): Widget;

export interface ReorderableListOptions {
  gap?: number;
  dragThreshold?: number;
  previewLabel?: string;
  onReorder?: (item: number, fromIndex: number, toIndex: number) => void | Promise<void>;
}

export function reorderableList(name: string, children: Widget[], options?: ReorderableListOptions): Widget;

// END GENERATED SUI WIDGET BINDINGS
