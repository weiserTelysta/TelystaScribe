"""Install the offline OCR worker. Optional --cache DIR with whl/ and weights/ enables network-free setup."""
import argparse, hashlib, json, os, shutil, subprocess, sys, tempfile, urllib.request, venv
from pathlib import Path

HASHES={
    'v6-small':('090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f','6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884'),
    'v6-medium':('92078b7355007ccfffcd4c8cd441a3afd4538904d06881b29a155e1e679907c2','eef444829dbbe18d7fea59a3f6eb75647518d2b3a9568d27c92e42940204894b'),
    'v5-mobile':('4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae','5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5')
}
def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('directory',type=Path)
    parser.add_argument('--cache',type=Path)
    parser.add_argument('--model',choices=HASHES,action='append')
    opts=parser.parse_args()
    dest=opts.directory.absolute()
    dest.mkdir(parents=True,exist_ok=True)
    python=dest/('env/Scripts/python.exe' if os.name=='nt' else 'env/bin/python')
    if not python.is_file():
        venv.create(dest/'env',with_pip=True)
    pip=[str(python),'-m','pip','install','--disable-pip-version-check','--only-binary=:all:']
    if opts.cache:
        pip+=['--no-index','--find-links',str(opts.cache/'whl')]
    subprocess.run(pip+['rapidocr==3.10.1','onnxruntime==1.32.0'],check=True)
    weights=dest/'weights'
    weights.mkdir(exist_ok=True)
    installed=[]
    for model,hashes in HASHES.items():
        version,tier=model.split('-')
        for part,expected in zip(('det','rec'),hashes):
            name=f'{"ch_" if version=="v5" else ""}PP-OCR{version}_{part}_{tier}.onnx'
            path=weights/name
            if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest()==expected:
                continue
            if model not in (opts.model or ['v6-small']):
                break
            with tempfile.TemporaryDirectory(dir=weights) as td:
                tmp=Path(td)/name
                if opts.cache:
                    shutil.copyfile(opts.cache/'weights'/name,tmp)
                else:
                    urllib.request.urlretrieve(f'https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCR{version}/{part}/{name}',tmp)
                if hashlib.sha256(tmp.read_bytes()).hexdigest()!=expected:
                    raise ValueError('Model checksum mismatch')
                os.replace(tmp,path)
        else:
            installed.append(model)
    worker=dest/'worker.py'
    source=Path(__file__).with_name('worker.py')
    if source.resolve()!=worker.resolve():
        shutil.copyfile(source,worker)
    manifest=dict(protocol=1,id='rapidocr',name='PP-OCR · ONNX',version='3.10.1',executable=str(python),args=['-I',str(worker),str(weights)],models=installed,regions=True)
    temp=dest/'plugin.json.tmp'
    temp.write_text(json.dumps(manifest,ensure_ascii=False,indent=2),encoding='utf-8')
    os.replace(temp,dest/'plugin.json')
if __name__=='__main__':
    main()
