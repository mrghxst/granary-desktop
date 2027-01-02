/** An Xbox-style controller in the language of the icon: a dark body, outlines and one lit dot. */
export function Controller() {
  return (
    <svg className="buttons" viewBox="0 0 1100 740" aria-hidden="true">
      <g className="body">
        <path data-key="trigger" d="M214 140C216 70 236 38 292 38C344 38 360 62 364 120V160H214Z" />
        <path data-key="trigger" d="M886 140C884 70 864 38 808 38C756 38 740 62 736 120V160H886Z" />
        <path data-key="bumper" d="M168 200C178 116 226 76 300 76H396C414 76 424 86 424 102V160L200 260Z" />
        <path data-key="bumper" d="M932 200C922 116 874 76 800 76H704C686 76 676 86 676 102V160L900 260Z" />
        <path d="M312 112H788C880 112 930 140 956 220C990 326 1034 470 1040 582C1044 668 1000 716 940 716C884 716 850 680 812 622C784 580 754 556 704 556H396C346 556 316 580 288 622C250 680 216 716 160 716C100 716 56 668 60 582C66 470 110 326 144 220C170 140 220 112 312 112Z" />
      </g>
      <g>
        <circle cx="290" cy="258" r="76" />
        <circle cx="290" cy="258" r="50" />
        <path d="M384 364H436V404H476V456H436V496H384V456H344V404H384Z" />
      </g>
      <circle cx="690" cy="430" r="76" />
      <circle cx="690" cy="430" r="50" />
      <circle cx="550" cy="176" r="30" />
      <circle data-key="view" cx="480" cy="258" r="18" />
      <circle cx="620" cy="258" r="18" />
      <circle data-key="y" cx="810" cy="178" r="46" />
      <circle data-key="x" cx="730" cy="258" r="46" />
      <circle data-key="b" cx="890" cy="258" r="46" />
      <circle cx="810" cy="338" r="46" />
      <circle data-key="a" className="lit" cx="810" cy="338" r="47.5" />
      <text x="810" y="190">Y</text>
      <text x="730" y="270">X</text>
      <text x="890" y="270">B</text>
      <text x="810" y="350" className="a">
        A
      </text>
    </svg>
  );
}
