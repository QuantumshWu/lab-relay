"""Executed only as the model's generated Python program in a sealed work box."""
import os
from pathlib import Path
import numpy as np
import matplotlib.pyplot as plt
from matplotlib.ticker import MultipleLocator
out=Path(os.environ["LABTWIN_OUTPUT_DIR"])
t=np.linspace(0,20,401)
p=np.sin(np.pi*100e3*t*1e-6)**2
assert np.allclose(p[[0,50,100,150,200]],[0,.5,1,.5,0])
np.savetxt(out/"population.csv",np.column_stack((t,p,1-p)),delimiter=",",
           header="time_us,excited,ground",comments="",fmt="%.8g")
fig,ax=plt.subplots(figsize=(9.6,5.3))
fig.subplots_adjust(left=.11,bottom=.18,right=.96,top=.81)
fig.text(.11,.903,"二能级系统的拉比振荡",size=20,weight="bold",color="#183656")
fig.text(.96,.904,r"$\Omega/2\pi=100\,\mathrm{kHz}$    ·    共振驱动    ·    无耗散",ha="right",color="#435e74")
ax.plot(t,p,color="#1856b1",lw=2.6,label=r"激发态 $P_e$")
ax.plot(t,1-p,color="#b14b12",lw=2.1,ls="--",label=r"基态 $P_g$")
ax.annotate(r"$\pi$ 脉冲  5 μs",xy=(5,1),xytext=(6.55,.86),arrowprops={"arrowstyle":"->","color":"#173752"})
ax.annotate("",(15,.29),(5,.29),arrowprops={"arrowstyle":"<->","color":"#008b81"})
ax.text(10,.33,"周期  10 μs",color="#007166",ha="center")
ax.set(xlim=(0,20),ylim=(-.04,1.08),xlabel="时间  (μs)",ylabel="布居概率")
ax.xaxis.set_major_locator(MultipleLocator(2.5))
ax.grid(color="#dfe6ed",lw=.7)
ax.set_axisbelow(True)
for side in ["right","top"]:ax.spines[side].set_visible(False)
ax.legend(loc="upper right",bbox_to_anchor=(1.02,-.12),ncols=2,frameon=False)
fig.text(.11,.046,"初态为基态。理想模型计算，非实测数据。",fontsize=9,color="#496679")
fig.savefig(out/"rabi.png")
print("LABTWIN_RABI_DONE")
