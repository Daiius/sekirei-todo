//! Next.js 版 (`nextjs/src/components/*`) と同じ見た目の部品。クラスは Next.js 版をそのまま写す。
//! アイコンは Heroicons (MIT, Tailwind Labs) の 24/outline の path をそのまま使う。

use topcoat::{
    Result,
    context::Cx,
    view::{View, component, view},
};

/// `components/Button.tsx` のクラス。
pub const BUTTON: &str = "border border-1 border-slate-500 rounded-md dark:border-slate-300 text-slate-500 dark:text-slate-100 p-1 hover:bg-slate-200 dark:hover:bg-slate-100/10 active:outline active:outline-1 active:outline-slate-400 dark:active:outline-slate-200 focus:outline focus:outline-1 focus:outline-slate-400 dark:focus:outline-slate-200";

/// `components/Input.tsx` のクラス。
pub const INPUT: &str = "border border-1 border-slate-300 dark:border-slate-800 bg-transparent focus:outline focus:outline-1 focus:outline-slate-300 hover:outline hover:outline-1 hover:outline-slate-500 rounded-md px-2 w-full";

/// Heroicons 24/outline の 1 本 path のアイコン。
#[component]
pub async fn hero_icon(cx: &Cx, d: &'static str, class: &'static str) -> Result<impl View> {
    Ok(view! {
        <svg
            xmlns="http://www.w3.org/2000/svg"
            fill="none"
            viewBox="0 0 24 24"
            stroke-width="1.5"
            stroke="currentColor"
            aria-hidden="true"
            class=(class)
        >
            <path stroke-linecap="round" stroke-linejoin="round" d=(d)></path>
        </svg>
    })
}

pub const ARROW_LEFT_END_ON_RECTANGLE: &str = "M15.75 9V5.25A2.25 2.25 0 0 0 13.5 3h-6a2.25 2.25 0 0 0-2.25 2.25v13.5A2.25 2.25 0 0 0 7.5 21h6a2.25 2.25 0 0 0 2.25-2.25V15M12 9l-3 3m0 0 3 3m-3-3h12.75";
pub const ARROW_RIGHT_START_ON_RECTANGLE: &str = "M15.75 9V5.25A2.25 2.25 0 0 0 13.5 3h-6a2.25 2.25 0 0 0-2.25 2.25v13.5A2.25 2.25 0 0 0 7.5 21h6a2.25 2.25 0 0 0 2.25-2.25V15m3 0 3-3m0 0-3-3m3 3H9";
pub const ELLIPSIS_VERTICAL: &str = "M12 6.75a.75.75 0 1 1 0-1.5.75.75 0 0 1 0 1.5ZM12 12.75a.75.75 0 1 1 0-1.5.75.75 0 0 1 0 1.5ZM12 18.75a.75.75 0 1 1 0-1.5.75.75 0 0 1 0 1.5Z";
pub const TRASH: &str = "m14.74 9-.346 9m-4.788 0L9.26 9m9.968-3.21c.342.052.682.107 1.022.166m-1.022-.165L18.16 19.673a2.25 2.25 0 0 1-2.244 2.077H8.084a2.25 2.25 0 0 1-2.244-2.077L4.772 5.79m14.456 0a48.108 48.108 0 0 0-3.478-.397m-12 .562c.34-.059.68-.114 1.022-.165m0 0a48.11 48.11 0 0 1 3.478-.397m7.5 0v-.916c0-1.18-.91-2.164-2.09-2.201a51.964 51.964 0 0 0-3.32 0c-1.18.037-2.09 1.022-2.09 2.201v.916m7.5 0a48.667 48.667 0 0 0-7.5 0";

/// `components/SekireiIcon.tsx`。尾 (`animate-tail-wag`) と胴を重ねる。
#[component]
pub async fn sekirei_icon(cx: &Cx, #[default] class: &'static str) -> Result<impl View> {
    let wrapper = format!("size-[200px] bg-radial from-slate-400 from-60% to-slate-200/10 {class}");
    Ok(view! {
        <div class=(wrapper.trim_end())>
            <svg
                xmlns="http://www.w3.org/2000/svg"
                width="256"
                height="256"
                viewBox="0 0 256 256"
                class="absolute size-[200px] animate-tail-wag origin-[60%_50%]"
            >
                <g>
                    <path
                        d="M 151.18069,117.16674 C 185.19644,133.54469 223.57912,148.91489 253.22793,166.3006 251.62726,167.48523 249.73172,166.90065 247.83361,166.3006 214.63015,150.72722 179.21948,139.43475 143.62163,128.50532 Z"
                        fill="#000000"
                        stroke-width="1"
                        stroke="#000000"
                    ></path>
                </g>
            </svg>
            <svg
                xmlns="http://www.w3.org/2000/svg"
                width="256"
                height="256"
                viewBox="0 0 256 256"
                class="absolute size-[200px]"
            >
                <g>
                    <path
                        d="M 37.818249,85.400347 C 37.47478,70.829093 38.943138,71.505529 38.943138,64.880118 38.943138,64.880118 33.701984,50.188443 26.456694,49.13386 15.368446,47.718286 9.125892,49.270627 3.1852571,47.392687 6.9808851,43.511765 11.408635,44.204038 22.51958,42.175954 27.173863,40.684859 33.595282,33.153209 45.073845,31.672184 55.927383,30.271802 66.538085,36.094229 71.43113,46.464597 73.558167,50.972658 77.653859,64.181891 82.308148,66.783196 123.40128,89.434037 160.25182,119.93812 194.01104,136.59752 156.24604,139.7599 145.49768,140.36713 128.85103,145.90609 105.95085,153.75948 58.095972,143.63632 42.689704,108.25569 39.773524,101.55866 38.019935,93.956657 37.818249,85.400347 Z"
                        fill="#ffffff"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                    <path
                        d="M 89.435808 145.54986 L 91.616718 153.10789 L 63.461968 188.18568 "
                        fill="none"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                    <path
                        d="M 96.199688 147.11109 L 98.92136 159.86896 L 72.99957 201.75753 "
                        fill="none"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                    <path
                        d="M 54.508914 187.89606 L 68.638163 181.73671 L 72.99957 187.79467 "
                        fill="none"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                    <path
                        d="M 63.881264 201.36365 L 77.219314 194.93859 L 82.308148 201.75753 "
                        fill="none"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                    <path
                        d="M 37.818249,85.400347 C 37.47478,70.829093 38.943138,71.505529 38.943138,64.880118 38.943138,64.880118 33.701984,50.188443 26.456694,49.13386 15.368446,47.718286 9.125892,49.270627 3.1852571,47.392687 6.9808851,43.511765 11.408635,44.204038 22.51958,42.175954 23.59872,41.830229 26.088267,41.574804 27.646995,41.574804 32.226964,41.574804 34.225918,38.834334 41.574804,39.050848 47.562792,39.227267 56.46637,43.439386 56.692915,42.933096 57.140188,41.933518 52.717856,38.059211 45.354332,37.037174 42.125358,36.589001 37.957642,36.607793 34.015749,37.795277 31.738507,38.48129 39.261672,32.422101 45.073845,31.672184 55.927383,30.271803 66.538085,36.094229 71.43113,46.464597 73.558167,50.972658 77.653859,64.181891 82.308148,66.783196 123.40128,89.434037 160.25182,119.93812 194.01104,136.59752 157.11882,113.38583 98.267719,109.6063 76.454995,92.402253 66.630403,84.653439 64.25197,79.370081 56.692915,75.590553 49.13386,77.878738 46.380431,92.419122 42.689704,108.25569 39.773524,101.55866 38.019935,93.956657 37.818249,85.400347 Z"
                        fill="#000000"
                        stroke="#000000"
                        stroke-width="1.23338"
                    ></path>
                </g>
                <circle
                    cx="39.200611"
                    cy="43.071724"
                    r="2.3967919"
                    fill="#ffffff"
                    stroke="#000000"
                    stroke-width="1.27029"
                ></circle>
            </svg>
        </div>
    })
}
