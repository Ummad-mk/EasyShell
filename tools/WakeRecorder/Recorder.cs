using System;
using System.IO;
using System.Diagnostics;
using System.Diagnostics.Eventing.Reader;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;
using System.Linq;
using System.Security.Principal;

class Recorder {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint ms,out IntPtr result);
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref Input info);
    struct Input { public uint size, tick; }
    [DllImport("ntdll.dll")] static extern int NtQuerySystemInformation(int id,[Out] Core[] data,int size,out int length);
    [StructLayout(LayoutKind.Sequential)] struct Core { public long idle,kernel,user,dpc,irq; public uint count; }
    static string root=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"EasyDock","WakeReports");
    static string dir,instance;
    static DateTime Now {get{return DateTime.UtcNow;}}
    static object sync=new object();
    static void Note(string s){lock(sync) File.AppendAllText(Path.Combine(dir,"timeline.txt"),Now.ToString("o")+" "+s+"\r\n");}
    static string Probe(bool shell){
        IntPtr h=IntPtr.Zero,r;
        for(int i=0;i<32;i++){
            h=FindWindowEx(shell?new IntPtr(-3):IntPtr.Zero,h,shell?"STATIC":"Shell_TrayWnd",shell?"rf-ui-watch":null);
            if(h==IntPtr.Zero) break;
            int pid; GetWindowThreadProcessId(h,out pid);
            try {using(var p=Process.GetProcessById(pid)){
                string n=p.ProcessName.ToLowerInvariant();
                if(shell?n!="easyspace"&&n!="easyshell":n!="explorer")continue;
                var t=Stopwatch.StartNew();
                bool ok=SendMessageTimeout(h,0,IntPtr.Zero,IntPtr.Zero,3,200,out r)!=IntPtr.Zero;
                return pid+":"+(ok?"ok":"timeout")+":"+t.ElapsedMilliseconds;
            }}catch(ArgumentException){}
        }
        return "absent";
    }
    static Core[] prev;
    static int lastGuard;
    static void CheckGuard(int pid){
        if(lastGuard==pid)return;
        string log=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),"EasyDock","shell-guard.log");
        try{
            using(var f=new FileStream(log,FileMode.Open,FileAccess.Read,FileShare.ReadWrite|FileShare.Delete)){
                f.Position=Math.Max(0,f.Length-16384);
                using(var reader=new StreamReader(f)){
                    var line=reader.ReadToEnd().Split('\n').LastOrDefault(s=>s.Contains("["+pid+"]") && s.Contains("emergency shortcut"));
                    if(line==null)return;
                    Note("Guard "+pid+" "+line.Substring(line.IndexOf("beside-guard")).Trim());
                    lastGuard=pid;
                }
            }
        }catch(IOException){}catch(UnauthorizedAccessException){}
    }
    static void Sample(StreamWriter cpu,StreamWriter apps){
        string time=Now.ToString("o");
        Core[] cores=new Core[Environment.ProcessorCount]; int len;
        if(NtQuerySystemInformation(8,cores,Marshal.SizeOf(typeof(Core))*cores.Length,out len)==0){
            if(prev!=null)for(int i=0;i<cores.Length;i++){
                var a=cores[i]; var b=prev[i]; long total=a.kernel-b.kernel+a.user-b.user;
                if(total>0) cpu.WriteLine("{0},{1},{2},{3},{4},{5}",time,i,1000-1000*(a.idle-b.idle)/total,(a.dpc-b.dpc)/10,(a.irq-b.irq)/10,a.count-b.count);
            }
            prev=cores;
        }
        foreach(var p in Process.GetProcesses())using(p){
            try{
                string name=p.ProcessName.ToLowerInvariant();
                if(name=="easyshell-shellguard")CheckGuard(p.Id);
                if(name!="easyspace"&&name!="easyshell"&&name!="easyshell-shellguard"&&name!="explorer"&&name!="dwm")continue;
                apps.WriteLine("{0},{1},{2},{3},{4},{5},{6}",time,name,p.Id,p.TotalProcessorTime.Ticks/10000,p.WorkingSet64,p.PrivateMemorySize64,p.Threads.Count);
            }catch(System.ComponentModel.Win32Exception){}catch(InvalidOperationException){}
        }
        Note("Explorer="+Probe(false)+" EasySpace="+Probe(true));
    }
    static void Gpu(){
        try{
            var cat=new PerformanceCounterCategory("GPU Engine");
            using(var file=new StreamWriter(Path.Combine(dir,"gpu.csv"))){
                file.AutoFlush=true; file.WriteLine("utc,engine,running_ticks");
                while(true){
                    var data=cat.ReadCategory()["Running Time"];
                    string time=Now.ToString("o");
                    foreach(InstanceData d in data.Values)if(d.RawValue>0)file.WriteLine("{0},{1},{2}",time,d.InstanceName,d.RawValue);
                    Thread.Sleep(3000);
                }
            }
        }catch(Exception e){Note("GPU counter unavailable "+e.Message);}
    }
    static DateTime LatestWake(){
        var q=new EventLogQuery("System",PathType.LogName,"*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=507 or EventID=107)]]");
        q.ReverseDirection=true;
        using(var reader=new EventLogReader(q))using(var e=reader.ReadEvent())
            return e==null?DateTime.MinValue:e.TimeCreated.Value.ToUniversalTime();
    }
    static bool Wpr(string args){
        var si=new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,"wpr.exe"),args+" -instancename "+instance);
        si.UseShellExecute=false; si.CreateNoWindow=true; si.RedirectStandardOutput=true; si.RedirectStandardError=true;
        using(var p=Process.Start(si)){
            var output=p.StandardOutput.ReadToEndAsync();var error=p.StandardError.ReadToEndAsync();
            if(!p.WaitForExit(180000)){p.Kill();Note("WPR timeout");return false;}
            Note("WPR "+p.ExitCode+" "+output.Result+" "+error.Result);
            return p.ExitCode==0;
        }
    }
    static void Run(bool smoke,bool admin){
        string spool=Directory.CreateDirectory(Path.Combine(dir,"raw")).FullName;
        string profile=Path.Combine(dir,"wake.wprp");
        using(var s=typeof(Recorder).Assembly.GetManifestResourceStream("wake.wprp"))
        using(var f=File.Create(profile))s.CopyTo(f);
        var drive=new DriveInfo(Path.GetPathRoot(dir));
        bool trace=admin && drive.AvailableFreeSpace>16000000000L && Wpr("-start \""+profile+"!EasyShellWake\" -filemode -recordtempto \""+spool+"\"");
        try{
            var start=Now; var last=start; DateTime? wake=null; bool candidate=false;
            Note("ARMED trace="+trace+" instance="+instance+" latestPowerEvent="+LatestWake().ToString("o"));
            new Thread(Gpu){IsBackground=true}.Start();
            using(var cpu=new StreamWriter(Path.Combine(dir,"cores.csv")))
            using(var apps=new StreamWriter(Path.Combine(dir,"processes.csv"))){
                cpu.AutoFlush=apps.AutoFlush=true;
                cpu.WriteLine("utc,core,busy_per_thousand,dpc_us,interrupt_us,interrupt_count");
                apps.WriteLine("utc,name,pid,cpu_ms,working_bytes,private_bytes,threads");
                for(int n=0;;n++){
                    Sample(cpu,apps);
                    var now=Now;
                    if((now-last).TotalSeconds>15){Note("Sampling gap "+(now-last).TotalSeconds);candidate=true;}
                    last=now;
                    if(!wake.HasValue && n%3==0 && LatestWake()>start)candidate=true;
                    var input=new Input{size=8};
                    if(!wake.HasValue && (smoke || (candidate && GetLastInputInfo(ref input) && unchecked((uint)Environment.TickCount-input.tick)<10000))){
                        wake=now;Note(smoke?"SIMULATED wake":"Wake and recent user input");
                    }
                    if(wake.HasValue && (now-wake.Value).TotalSeconds>=(smoke?5:180)){Note("Observation complete");break;}
                    if(!wake.HasValue && (now-start).TotalMinutes>=35){Note("Arm timeout");break;}
                    if(File.Exists(Path.Combine(dir,"stop.txt"))){Note("Stop requested");break;}
                    if(n%5==0 && (drive.AvailableFreeSpace<12000000000L || new DirectoryInfo(spool).GetFiles("*",SearchOption.AllDirectories).Sum(f=>f.Length)>=4000000000L)){Note("Disk limit");break;}
                    Thread.Sleep(1000);
                }
            }
        }finally{
            if(trace){
                Note("Saving trace");
                if(!Wpr("-stop \""+Path.Combine(dir,"wake.etl")+"\""))Note("Merge failed, check raw files and WPR status");
            }
            Note("Finished");
        }
    }
    static void Main(string[] args){
        bool smoke=args.Contains("--test");
        bool admin=new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);
        Directory.CreateDirectory(root);
        if(!admin && args.Contains("--elevate")){
            try{
                var si=new ProcessStartInfo(typeof(Recorder).Assembly.Location,smoke?"--test":"");
                si.UseShellExecute=true; si.Verb="runas"; si.WindowStyle=ProcessWindowStyle.Hidden;
                Process.Start(si); return;
            }catch(Exception e){File.AppendAllText(Path.Combine(root,"elevation.log"),Now+" "+e.Message+"\r\n");}
        }
        bool first;
        using(var mutex=new Mutex(true,@"Local\EasySpaceDiagnosticsSingle",out first)){
            if(!first)return;
            instance="EasyDiag"+Process.GetCurrentProcess().Id;
            dir=Directory.CreateDirectory(Path.Combine(root,(smoke?"test-":"EasySpace-")+Now.ToString("yyyyMMdd-HHmmss")+"-"+instance)).FullName;
            try{Run(smoke,admin);}catch(Exception e){Note("ERROR "+e);}
        }
    }
}
