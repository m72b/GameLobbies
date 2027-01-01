// The app icon (src-tauri/app-icon.svg): Roboto Bold "GL" outlines, no tile. Keep the path in step with the app
// icon if the icon changes. The letters are a clip over the `--logo-mark` fill, set together with the name's.
import { useId } from 'react'

const PATH = "M512.4 491.3L512.4 706.0Q482.4 741.9 427.8 761.6Q373.1 781.4 306.6 781.4L306.6 781.4Q236.7 781.4 184.1 750.9Q131.4 720.4 102.8 662.4Q74.1 604.4 73.4 526.1L73.4 526.1L73.4 489.5Q73.4 408.9 100.6 350.0Q127.7 291.1 178.9 259.8Q230.1 228.6 298.8 228.6L298.8 228.6Q394.5 228.6 448.4 274.2Q502.4 319.9 512.4 407.1L512.4 407.1L404.5 407.1Q397.1 360.9 371.8 339.5Q346.5 318.0 302.1 318.0L302.1 318.0Q245.6 318.0 216.0 360.5Q186.5 403.0 186.1 486.9L186.1 486.9L186.1 521.3Q186.1 605.9 218.2 649.1Q250.4 692.3 312.5 692.3L312.5 692.3Q374.9 692.3 401.5 665.7L401.5 665.7L401.5 573.0L300.6 573.0L300.6 491.3L512.4 491.3ZM715.2 236L715.2 684.9L950.6 684.9L950.6 774L604.4 774L604.4 236L715.2 236Z"

export function GlMark({ size = 18, className }: { size?: number; className?: string }) {
  const id = 'gl-' + useId().replace(/:/g, '')
  return (
    <span className={'gl-mark-box' + (className ? ' ' + className : '')} style={{ width: size, height: size }} aria-hidden="true">
      <svg className="gl-mark-clip" width="0" height="0" focusable="false">
        <clipPath id={id} clipPathUnits="objectBoundingBox">
          <path transform="scale(0.0011160714) translate(-64 -56)" d={PATH} />
        </clipPath>
      </svg>
      <span className="gl-mark-fill" style={{ clipPath: 'url(#' + id + ')' }} />
    </span>
  )
}
