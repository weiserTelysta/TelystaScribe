"""TelystaScribe OCR protocol 1. Works from local ONNX files, no downloads."""
import base64
import contextlib
import json
from pathlib import Path
import sys

def load_engine(name, root):
    from rapidocr import RapidOCR, ModelType, OCRVersion
    legacy = name == 'v5-mobile'
    version = OCRVersion.PPOCRV5 if legacy else OCRVersion.PPOCRV6
    model = ModelType(name.split('-')[1])
    options = {'Global.log_level':'error', 'Global.use_cls':False, 'Global.text_score':0.35,
               'EngineConfig.onnxruntime.intra_op_num_threads':4,
               'EngineConfig.onnxruntime.inter_op_num_threads':1,
               'Det.limit_type':'max','Det.limit_side_len':1536}
    for part in ('Det', 'Rec'):
        filename = f'{"ch_" if legacy else ""}{version.value}_{part.lower()}_{model.value}.onnx'
        path = root / filename
        if not path.is_file():
            raise FileNotFoundError(filename)
        options[part+'.model_path'] = str(path)
        options[part+'.model_type'] = model
        options[part+'.ocr_version'] = version
    return RapidOCR(params=options)

def paragraph_text(regions, vertical):
    """Reconstruct paragraphs without guessing missing punctuation or characters."""
    import re
    lines=[r['text'].strip() for r in regions]
    if not vertical:
        blocks=[]
        for i,line in enumerate(lines):
            if not i:
                blocks.append(line)
                continue
            previous=lines[i-1]
            left=regions[i]['bounds'][0]-regions[i-1]['bounds'][0]
            if (left>0.025 or len(previous)<10 or len(line)<6 or
                re.match(r'^(第.{1,8}[章節节卷]|[①-⑳])',line) or
                previous.endswith(('。','？','！','：','」','”','.','?','!'))):
                blocks.append(line)
            else:
                sep=' ' if previous[-1:].isascii() and line[:1].isascii() else ''
                blocks[-1]+=sep+line
        return '\n\n'.join(blocks)
    blocks=[]
    headings=('校記','校记','集注','集註','彙評','箋評','笺评')
    for i,line in enumerate(lines):
        # A short title, a single unpunctuated classical stanza, then
        # an apparatus heading. Retain circled references on the previous line.
        if 0<i<len(lines)-1 and len(lines[i-1])<=12 and lines[i+1] in headings:
            glyphs=re.findall(r'[一-鿿㐀-䶿][①-⑳]*',line)
            if ''.join(glyphs)==line and len(glyphs) in (20,28,40,56):
                step=7 if len(glyphs)%7==0 else 5
                line='\n'.join(''.join(glyphs[j:j+step]) for j in range(0,len(glyphs),step))
        blocks.append(line)
    return '\n\n'.join(blocks)

def recognize(engine, data):
    import numpy as np
    import cv2
    image = cv2.imdecode(np.frombuffer(data,dtype=np.uint8),cv2.IMREAD_COLOR)
    h,w = image.shape[:2]
    result=engine(image)
    regions=[]
    vertical=0
    if result.txts:
        for points,s,score in zip(result.boxes,result.txts,result.scores):
            x,y=points.min(axis=0)
            r,b=points.max(axis=0)
            if x>=r or y>=b or not s.strip():
                continue
            vertical+=int(b-y>2*(r-x))
            bounds=[min(1.,max(0.,float(v))) for v in (x/w,y/h,r/w,b/h)]
            regions.append(dict(text=s,bounds=bounds,confidence=float(score),kind='line'))
    if vertical>len(regions)/2:
        regions.sort(key=lambda item:(-round(item['bounds'][2]*100),item['bounds'][1]))
    warnings=[] if regions else ['本页未检出文字，请对照原图。']
    return dict(text=paragraph_text(regions,vertical>len(regions)/2),regions=regions,warnings=warnings)

def main():
    model,engine=None,None
    for line in sys.stdin.buffer:
        msg=json.loads(line)
        assert msg['protocol']==1 and msg['model'] in ('v6-small','v6-medium','v5-mobile')
        with contextlib.redirect_stdout(sys.stderr):
            if msg['model']!=model:
                model=msg['model']
                engine=load_engine(model,Path(sys.argv[1]))
            result=recognize(engine,base64.b64decode(msg['png'],validate=True))
        print(json.dumps(dict(protocol=1,page=msg['page'],**result)),flush=True)

if __name__=='__main__':
    main()
