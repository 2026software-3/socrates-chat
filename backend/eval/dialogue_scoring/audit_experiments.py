"""Offline recomputation of saved, validated ledgers. No model calls or database writes.
Rejected turns remain gaps; threshold crossings are NOT simulated conversation endings.
"""
import argparse
import csv
import json
import math
from pathlib import Path

KINDS=['CORE_CLAIM','NEW_REASON','PREMISE_CLARIFIED','COUNTEREXAMPLE_ANSWERED','BOUNDARY_CONFIRMED','CONTRADICTION_RESOLVED']

def axis_totals(branches,events,parameters):
    raw={b['id']:0. for b in branches if b['status']=='active'}
    seen=set()
    for e in events:
        key=(e['branch'],' '.join(e['proposition'].lower().split()))
        if e['active'] and e['branch'] in raw and key not in seen:
            raw[e['branch']]+=parameters['event_weights'][KINDS.index(e['kind'])]
            seen.add(key)
    return raw,{k:v if parameters.get('uncapped_axes',False) else min(v,parameters['branch_max']) for k,v in raw.items()}

def calculate_f(p,d,h,parameters):
    if not all(math.isfinite(x) for x in [p,d,h]) or min(p,d)<0 or not 0<=h<=1:raise ValueError('invalid scores')
    z=parameters['theta_p']*-math.expm1(-p/parameters['tau_p'])-parameters['theta_d']*-math.expm1(-d/parameters['tau_d'])+parameters['theta_h']*h+parameters['bias']
    return 1/(1+math.exp(-z)) if z>=0 else math.exp(z)/(1+math.exp(z))

def compare(debug):
    p=debug['snapshot']['parameters']
    settings={
        'A':dict(description='Actual baseline: axis-cap mode from snapshot; no global cap; existing exponential',raw=False,cap=None,theta=p['theta_p'],tau=p['tau_p']),
        'B':dict(description='Hypothetical global cap 200 on existing per-axis totals',raw=False,cap=200,theta=p['theta_p'],tau=p['tau_p']),
        'C':dict(description='No global cap: already the baseline',raw=False,cap=None,theta=p['theta_p'],tau=p['tau_p'],equivalent_to='A'),
        'D':dict(description='Exponential normalization: already the baseline',raw=False,cap=None,theta=p['theta_p'],tau=p['tau_p'],equivalent_to='A'),
        'E':dict(description='D with theta_p=1.2 only',raw=False,cap=None,theta=1.2,tau=p['tau_p']),
        'RAW':dict(description='Additional explicit hypothesis: remove single-axis decision cap',raw=True,cap=None,theta=p['theta_p'],tau=p['tau_p']),
    }
    for tau in [50,100,150,200]:
        settings['TAU'+str(tau)]=dict(description='Raw hypothesis, theta unchanged; tau_p='+str(tau),raw=True,cap=None,theta=p['theta_p'],tau=tau)
    groups={k:dict(s,rows=[],first_ready_turn=None) for k,s in settings.items()}
    baseline_error=0.
    for e in debug['evaluations']:
        for name,s in settings.items():
            row=dict(turn=e['revision'],accepted=e['accepted'],p_raw=None,p_total=None,p_effective=None,d=None,h=None,f=None,ready=None,reason=e['reason'])
            if e['accepted']:
                z=e['debug'];observed=z.get('progress_observed') is not False;raw,capped=axis_totals(z['branches'],z['events'],p)
                total=sum(raw.values()) if s['raw'] else sum(capped.values())
                if s['cap'] is not None:total=min(total,s['cap'])
                q=dict(p,theta_p=s['theta'],tau_p=s['tau'])
                f=calculate_f(total,z['after']['d'],z['after']['h'],q)
                ready=f>=p['ready_threshold'] or z['after']['h']>=p['stagnation_threshold']
                row.update(p_raw=sum(raw.values()),p_total=total,p_effective=-math.expm1(-total/q['tau_p']),d=z['after']['d'],h=z['after']['h'] if observed else None,f=f if observed else None,ready=ready if observed else None)
                if observed and ready and groups[name]['first_ready_turn'] is None:groups[name]['first_ready_turn']=e['revision']
                if name=='A':baseline_error=max(baseline_error,abs(f-z['after']['f']),abs(total-z['after']['p']))
            groups[name]['rows'].append(row)
    return dict(mode='fixed_validated_ledger_recompute',semantic_reanalysis=False,model_calls=0,parameters=p,baseline_max_error=baseline_error,groups=groups,
                warning='B is a hypothetical new global cap. C and D equal baseline by source audit. H/D and semantic events are held fixed. No hypothetical ending is claimed.')

def main():
    a=argparse.ArgumentParser();a.add_argument('input',type=Path);a.add_argument('--output',type=Path,required=True);args=a.parse_args()
    source=json.loads(args.input.read_text(encoding='utf-8-sig'));debug=source.get('debug',source)
    result=compare(debug);args.output.mkdir(parents=True,exist_ok=True)
    (args.output/'comparison.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
    with (args.output/'comparison.csv').open('w',newline='',encoding='utf-8') as f:
        rows=[dict(group=k,**r) for k,v in result['groups'].items() for r in v['rows']]
        writer=csv.DictWriter(f,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)
    import matplotlib
    matplotlib.use('Agg')
    import matplotlib.pyplot as plt
    fig,axes=plt.subplots(4,1,figsize=(11,12),sharex=True)
    baseline=result['groups']['A']['rows'];xs=[r['turn'] for r in baseline]
    axes[0].plot(xs,[r['p_raw'] for r in baseline],label='P raw');axes[0].plot(xs,[r['p_total'] for r in baseline],label='P decision (snapshot)')
    for ax,key in zip(axes[1:3],['d','h']):ax.plot(xs,[r[key] for r in baseline]);ax.set_ylabel(key.upper())
    axes[0].set_ylabel('P');axes[0].legend();axes[2].axhline(result['parameters']['stagnation_threshold'],ls='--',color='gray')
    for name in ['A','E','RAW','TAU50','TAU100','TAU150','TAU200']:
        axes[3].plot(xs,[r['f'] for r in result['groups'][name]['rows']],label=name)
    axes[3].axhline(result['parameters']['ready_threshold'],ls='--',color='gray');axes[3].set_ylabel('F');axes[3].set_xlabel('Observed turn');axes[3].legend(ncol=4)
    for ax in axes:ax.grid(alpha=.2)
    fig.suptitle('Fixed validated ledgers; rejected turns are gaps; not a model-quality evaluation')
    fig.tight_layout();fig.savefig(args.output/'comparison.png',dpi=160);fig.savefig(args.output/'comparison.svg');plt.close(fig)
    print(json.dumps(dict(mode=result['mode'],model_calls=0,baseline_max_error=result['baseline_max_error'],first_ready_turn={k:v['first_ready_turn'] for k,v in result['groups'].items()})))

if __name__=='__main__':main()
