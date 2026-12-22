//! The pages of the test, on 127.0.0.1 only.
//!
//! `/page/<number>?ground=RRGGBB&rows=N&late=MS&slow=MS`: a page that paints its
//! ground first and its content later, as a web app does. `rows` makes the
//! page heavy, `late` holds the content back after the load, and `slow`
//! holds the answer of the server. The top 200 px have no code: the card of a
//! tab under the pointer covers a part of them.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

/// The width of one cell of a bar code and the height of the code, in CSS
/// pixels.
pub const CELL: f32 = 10.0;
pub const CODE_HEIGHT: f32 = 24.0;
/// The first cells of each code: no page content looks like it.
pub const SYNC: [bool; 8] = [true, false, true, true, false, false, true, false];
pub const ID_BITS: usize = 6;
pub const COUNT_BITS: usize = 14;
/// Two bits of check: the sum of the other cells after the sync, modulo 4.
pub const CELLS: usize = SYNC.len() + ID_BITS + COUNT_BITS + 2;

/// Reads the cells of a code: the number of the page and its counter.
pub fn decode(cells: &[bool; CELLS]) -> Option<(u32, u32)> {
    if cells[..SYNC.len()] != SYNC {
        return None;
    }
    let number = |from: usize, bits: usize| cells[from..from + bits].iter().fold(0u32, |n, b| n << 1 | u32::from(*b));
    let id = number(SYNC.len(), ID_BITS);
    let count = number(SYNC.len() + ID_BITS, COUNT_BITS);
    let check = number(CELLS - 2, 2);
    let ones = cells[SYNC.len()..CELLS - 2].iter().filter(|b| **b).count() as u32;
    (check == ones % 4).then_some((id, count))
}

pub struct Server {
    pub port: u16,
}

pub fn serve() -> std::io::Result<Server> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = answer(stream);
            });
        }
    });
    Ok(Server { port })
}

impl Server {
    pub fn page(&self, id: u32, ground: &str, rows: u32, late: u32, slow: u32) -> String {
        format!("http://127.0.0.1:{}/page/{id}?ground={ground}&rows={rows}&late={late}&slow={slow}", self.port)
    }
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut line = String::new();
    let mut reader = BufReader::new(stream.try_clone()?);
    reader.read_line(&mut line)?;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (route, query) = path.split_once('?').unwrap_or((&path, ""));
    let value = |name: &str| query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap_or("");
    let body = match route.strip_prefix("/page/").and_then(|n| n.parse::<u32>().ok()) {
        Some(id) => {
            std::thread::sleep(Duration::from_millis(value("slow").parse().unwrap_or(0)));
            PAGE.replace("__ID__", &id.to_string())
                .replace("__GROUND__", value("ground"))
                .replace("__ROWS__", value("rows"))
                .replace("__LATE__", value("late"))
        }
        None => String::new(),
    };
    let status = if body.is_empty() { "404 Not Found" } else { "200 OK" };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

const PAGE: &str = r##"<!doctype html><html><head><meta charset=utf-8><title>Page __ID__</title><style>
html,body{margin:0;background:#__GROUND__;font:14px/1.5 "Segoe UI",sans-serif}
canvas{position:fixed;left:48px;z-index:9}
main{padding:60px 60px 60px 420px}
p{margin:6px 0;padding:6px 10px;border-radius:6px}
</style></head><body><script>
const id=__ID__,rows=+"__ROWS__"||0,late=+"__LATE__"||0,W=10,H=24,SYNC=[1,0,1,1,0,0,1,0];
const dark=parseInt("__GROUND__".slice(0,2),16)<128;
function start(){
  const main=document.createElement('main');
  for(let i=0;i<rows;i++){const p=document.createElement('p');
    p.textContent=`Page ${id}, row ${i}: `+'lorem ipsum dolor sit amet '.repeat(4);
    p.style.color=dark?'#ddd':'#222';p.style.background=`hsla(${id*67%360},70%,50%,${.12+(i%5)*.05})`;main.append(p)}
  document.body.append(main);
  const codes=['top:200px','top:calc(50% + 40px)','bottom:24px'].map(s=>{const c=document.createElement('canvas');
    c.style.cssText=s;c.width=300*devicePixelRatio;c.height=H*devicePixelRatio;c.style.width='300px';c.style.height=H+'px';
    document.body.append(c);return c.getContext('2d',{willReadFrequently:true})});
  let n=0;
  const draw=()=>{n=(n+1)&16383;
    const bits=[];for(let b=5;b>=0;b--)bits.push(id>>b&1);for(let b=13;b>=0;b--)bits.push(n>>b&1);
    const sum=bits.reduce((a,b)=>a+b,0)%4;const all=[...SYNC,...bits,sum>>1,sum&1];
    for(const g of codes){g.setTransform(devicePixelRatio,0,0,devicePixelRatio,0,0);
      all.forEach((b,i)=>{g.fillStyle=b?'#fff':'#000';g.fillRect(i*W,0,W,H)})}
    requestAnimationFrame(draw)};
  draw();
}
addEventListener('load',()=>setTimeout(start,late));
</script></body></html>"##;
